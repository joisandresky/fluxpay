use fluxpay_core::{
    application::errors::CoreRepositoryError,
    domain::payment::{
        CaptureMode, PaymentAttemptStatus, PaymentClosure, PaymentMethod, PaymentStatus,
    },
};
use fluxpay_telemetry::metrics::metrics;
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Postgres, Transaction, types::Json};
use ulid::Ulid;

use super::{
    map_sqlx_error,
    pg_payment_repo::{LockedIntent, PgPaymentRepository},
};
use crate::{
    merchant_routing::load_overrides,
    provider_result::{ApplyOutcome, VerifiedResult, apply_verified_result},
    provider_routing::ProviderRouting,
};

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct OperationRequest {
    pub operation_id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub merchant_ref: String,
    pub amount: i64,
    pub currency: String,
    pub method: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authorization_ref: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub related_ref: Option<String>,
}

#[derive(Deserialize)]
pub struct OperationReceipt {
    #[serde(flatten)]
    pub(crate) request: OperationRequest,
    pub(crate) status: String,
    pub(crate) provider_ref: String,
    pub(crate) version: i32,
}

impl OperationReceipt {
    pub(crate) fn into_verified(self, provider_id: &str) -> VerifiedResult {
        VerifiedResult {
            provider_id: provider_id.to_owned(),
            operation_id: self.request.operation_id.clone(),
            operation_type: self.request.kind.clone(),
            merchant_ref: self.request.merchant_ref.clone(),
            amount: self.request.amount,
            currency: self.request.currency.clone(),
            method: self.request.method.clone(),
            authorization_ref: self.request.authorization_ref.clone(),
            related_ref: self.request.related_ref.clone(),
            status: self.status,
            provider_ref: self.provider_ref,
            version: self.version,
        }
    }
}

pub(crate) enum OperationOwner {
    Attempt(String),
    Refund(String),
    Settlement(String),
    Payout(String),
}

#[derive(sqlx::FromRow)]
pub struct ClaimedOperation {
    pub(crate) provider_id: String,
    pub(crate) provider_origin: String,
    pub(crate) request: Json<OperationRequest>,
    pub inquiry: bool,
    lease_token: String,
    attempts: i32,
}

#[derive(Clone)]
pub struct PgProviderJobs(PgPool);

#[derive(Debug, thiserror::Error)]
pub enum EnqueuePaymentError {
    #[error("payment intent not found")]
    NotFound,
    #[error("unsupported capture mode")]
    UnsupportedCaptureMode,
    #[error("no eligible provider for this payment method")]
    NoProvider,
    #[error(transparent)]
    Repository(#[from] CoreRepositoryError),
}

impl PgProviderJobs {
    pub fn new(pool: PgPool) -> Self {
        Self(pool)
    }

    pub async fn enqueue_payment(
        &self,
        routing: &ProviderRouting,
        merchant_id: &str,
        intent_id: &str,
    ) -> Result<String, EnqueuePaymentError> {
        let mut tx = self.0.begin().await.map_err(Self::db_error)?;
        let (_, operation_id) = Self::enqueue(
            &mut tx,
            routing,
            merchant_id,
            intent_id,
            PaymentMethod::CardTest,
        )
        .await?;
        tx.commit().await.map_err(Self::db_error)?;
        Ok(operation_id)
    }

    pub(crate) async fn enqueue(
        tx: &mut Transaction<'_, Postgres>,
        routing: &ProviderRouting,
        merchant_id: &str,
        intent_id: &str,
        method: PaymentMethod,
    ) -> Result<(String, String), EnqueuePaymentError> {
        let intent = PgPaymentRepository::lock_intent(tx, merchant_id, intent_id)
            .await?
            .ok_or(EnqueuePaymentError::NotFound)?;

        let capture_mode: String =
            sqlx::query_scalar("SELECT capture_mode FROM payment_intents WHERE id = $1")
                .bind(intent_id)
                .fetch_one(&mut **tx)
                .await
                .map_err(Self::db_error)?;
        let (mode, operation) = match capture_mode.as_str() {
            "AUTOMATIC" => (CaptureMode::Automatic, "CHARGE"),
            "MANUAL" if method == PaymentMethod::CardTest => (CaptureMode::Manual, "AUTHORIZE"),
            _ => return Err(EnqueuePaymentError::UnsupportedCaptureMode),
        };
        let (custom_version, overrides) = load_overrides(&mut *tx, merchant_id)
            .await
            .map_err(EnqueuePaymentError::Repository)?;
        let route = routing
            .select_with_overrides(method, mode, &overrides, custom_version)
            .ok_or(EnqueuePaymentError::NoProvider)?;

        let attempt_id = PgPaymentRepository::insert_attempt(tx, intent_id, &intent).await?;
        let operation_id = Ulid::generate().to_string();
        let request = OperationRequest {
            operation_id: operation_id.clone(),
            kind: operation.into(),
            merchant_ref: merchant_id.into(),
            amount: intent.amount,
            currency: intent.currency.clone(),
            method: method.as_str().into(),
            authorization_ref: None,
            related_ref: None,
        };

        Self::insert_operation_and_job(
            tx,
            OperationOwner::Attempt(attempt_id.clone()),
            &route.provider.id,
            &route.provider.base_url,
            i64::from(route.config_version),
            route.reason,
            &request,
        )
        .await?;

        Ok((attempt_id, operation_id))
    }

    pub(crate) async fn insert_operation_and_job(
        tx: &mut Transaction<'_, Postgres>,
        owner: OperationOwner,
        provider_id: &str,
        provider_origin: &str,
        routing_version: i64,
        routing_reason: &str,
        request: &OperationRequest,
    ) -> Result<(), CoreRepositoryError> {
        let (attempt_id, refund_id, settlement_id, payout_id) = match owner {
            OperationOwner::Attempt(id) => (Some(id), None, None, None),
            OperationOwner::Refund(id) => (None, Some(id), None, None),
            OperationOwner::Settlement(id) => (None, None, Some(id), None),
            OperationOwner::Payout(id) => (None, None, None, Some(id)),
        };
        sqlx::query(
            "INSERT INTO provider_operations
             (id, attempt_id, refund_id, settlement_id, payout_id, provider_id, provider_origin,
              routing_version, routing_reason, request)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        )
        .bind(&request.operation_id)
        .bind(attempt_id)
        .bind(refund_id)
        .bind(settlement_id)
        .bind(payout_id)
        .bind(provider_id)
        .bind(provider_origin)
        .bind(routing_version)
        .bind(routing_reason)
        .bind(Json(request))
        .execute(&mut **tx)
        .await
        .map_err(Self::db_error)?;

        sqlx::query("INSERT INTO provider_jobs (operation_id) VALUES ($1)")
            .bind(&request.operation_id)
            .execute(&mut **tx)
            .await
            .map_err(Self::db_error)?;
        Ok(())
    }

    pub async fn enqueue_capture(
        &self,
        merchant_id: &str,
        intent_id: &str,
    ) -> Result<String, EnqueuePaymentError> {
        let mut tx = self.0.begin().await.map_err(Self::db_error)?;
        let intent = PgPaymentRepository::lock_intent(&mut tx, merchant_id, intent_id)
            .await?
            .ok_or(EnqueuePaymentError::NotFound)?;
        if intent.status()? != PaymentStatus::Authorized || intent.requested_closure()?.is_some() {
            return Err(CoreRepositoryError::Conflict.into());
        }

        let id = Self::enqueue_follow_up(&mut tx, intent_id, &intent, "CAPTURE").await?;
        tx.commit().await.map_err(Self::db_error)?;
        Ok(id)
    }

    pub async fn close_payment(
        &self,
        merchant_id: &str,
        intent_id: &str,
        closure: PaymentClosure,
    ) -> Result<Option<String>, EnqueuePaymentError> {
        let mut tx = self.0.begin().await.map_err(Self::db_error)?;
        let intent = PgPaymentRepository::lock_intent(&mut tx, merchant_id, intent_id)
            .await?
            .ok_or(EnqueuePaymentError::NotFound)?;

        PgPaymentRepository::apply_closure_request(&mut tx, intent_id, &intent, closure).await?;
        let operation = if intent.status()? == PaymentStatus::Authorized {
            Some(Self::enqueue_follow_up(&mut tx, intent_id, &intent, "VOID").await?)
        } else {
            None
        };

        tx.commit().await.map_err(Self::db_error)?;
        Ok(operation)
    }

    pub(crate) async fn enqueue_follow_up(
        tx: &mut Transaction<'_, Postgres>,
        intent_id: &str,
        intent: &LockedIntent,
        kind: &str,
    ) -> Result<String, CoreRepositoryError> {
        let operation_id = Ulid::generate().to_string();
        let attempt_id: String = sqlx::query_scalar(
            "INSERT INTO provider_operations
             (id, attempt_id, provider_id, provider_origin, routing_version, routing_reason, request)
             SELECT $2, op.attempt_id, op.provider_id, op.provider_origin, op.routing_version,
                    op.routing_reason, op.request || jsonb_build_object(
                        'operation_id', $2::text, 'type', $3::text, 'authorization_ref', op.provider_ref
                    )
             FROM provider_operations op JOIN payment_attempts attempt ON attempt.id = op.attempt_id
             WHERE attempt.payment_intent_id = $1 AND attempt.status = 'AUTHORIZED'
               AND op.request->>'type' = 'AUTHORIZE' AND op.status = 'SUCCEEDED'
             RETURNING attempt_id",
        )
        .bind(intent_id)
        .bind(&operation_id)
        .bind(kind)
        .fetch_optional(&mut **tx)
        .await
        .map_err(Self::db_error)?
        .ok_or(CoreRepositoryError::Conflict)?;

        PgPaymentRepository::apply_attempt_status(
            tx,
            intent_id,
            &attempt_id,
            intent,
            PaymentAttemptStatus::Submitted,
        )
        .await?
        .ok_or(CoreRepositoryError::Unexpected)?;
        sqlx::query("INSERT INTO provider_jobs (operation_id) VALUES ($1)")
            .bind(&operation_id)
            .execute(&mut **tx)
            .await
            .map_err(Self::db_error)?;

        Ok(operation_id)
    }

    pub async fn claim(&self) -> Result<Option<ClaimedOperation>, CoreRepositoryError> {
        sqlx::query_as(
            "WITH picked AS (
                SELECT operation_id, attempts FROM provider_jobs
                WHERE (state IN ('READY', 'DEAD') AND available_at <= now())
                   OR (state = 'LEASED' AND lease_until <= now())
                ORDER BY CASE WHEN state = 'LEASED' THEN lease_until ELSE available_at END, operation_id
                LIMIT 1 FOR UPDATE SKIP LOCKED
             )
             UPDATE provider_jobs AS job
             SET state = 'LEASED', lease_token = $1, lease_until = clock_timestamp() + interval '30 seconds',
                 attempts = least(picked.attempts + 1, 5)
             FROM picked
             JOIN provider_operations AS op ON op.id = picked.operation_id
             WHERE job.operation_id = picked.operation_id
             RETURNING op.provider_id, op.provider_origin, op.request, job.lease_token, job.attempts,
                       picked.attempts > 0 AS inquiry",
        )
        .bind(Ulid::generate().to_string())
        .fetch_optional(&self.0)
        .await
        .map_err(Self::db_error)
        .map(|job| {
            if job.is_some() {
                metrics().jobs_claimed.with_label_values(&["provider"]).inc();
            }
            job
        })
    }

    pub async fn finish(
        &self,
        job: &ClaimedOperation,
        receipt: Option<OperationReceipt>,
    ) -> Result<bool, CoreRepositoryError> {
        let verified = receipt.and_then(|receipt| {
            let verified = receipt.into_verified(&job.provider_id);
            let request = &job.request.0;
            (verified.matches_request(request) && verified.valid_shape(request)).then_some(verified)
        });

        let mut tx = self.0.begin().await.map_err(Self::db_error)?;
        let owned: Option<(String, i32)> = sqlx::query_as(
            "SELECT lease_token, attempts FROM provider_jobs
             WHERE operation_id = $1 AND lease_token = $2 AND state = 'LEASED'
               AND lease_until > clock_timestamp()
             FOR UPDATE",
        )
        .bind(&job.request.operation_id)
        .bind(&job.lease_token)
        .fetch_optional(&mut *tx)
        .await
        .map_err(Self::db_error)?;
        if owned.is_none() {
            return Ok(false);
        }

        let backoff_seconds = f64::from(1 << job.attempts.min(30));
        let (job_state, next_state, outcome_label) = if let Some(verified) = verified {
            match apply_verified_result(&mut tx, &verified).await? {
                ApplyOutcome::Applied | ApplyOutcome::Duplicate | ApplyOutcome::Quarantined => {
                    ("DONE", "DONE", "done")
                }
                ApplyOutcome::Pending => ("READY", "READY", "retry"),
            }
        } else {
            self.mark_unresolved(&mut tx, job).await?;
            ("READY", "RETRY_WAIT", "retry")
        };

        sqlx::query(
            "UPDATE provider_jobs
             SET state = $3, lease_token = NULL, lease_until = NULL,
                 available_at = CASE WHEN $3 = 'DONE' THEN now()
                                     ELSE clock_timestamp() + make_interval(secs => $4) END
             WHERE operation_id = $1 AND lease_token = $2",
        )
        .bind(&job.request.operation_id)
        .bind(&job.lease_token)
        .bind(next_state_for_db(next_state, job_state))
        .bind(backoff_seconds)
        .execute(&mut *tx)
        .await
        .map_err(Self::db_error)?;

        tx.commit().await.map_err(Self::db_error)?;
        metrics()
            .jobs_finished
            .with_label_values(&["provider", outcome_label])
            .inc();
        Ok(true)
    }

    async fn mark_unresolved(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        job: &ClaimedOperation,
    ) -> Result<(), CoreRepositoryError> {
        let operation_id = &job.request.operation_id;
        let (status, attempt_id, refund_id, settlement_id, payout_id): (
            String,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
        ) = sqlx::query_as(
            "SELECT status, attempt_id, refund_id, settlement_id, payout_id
             FROM provider_operations WHERE id = $1 FOR UPDATE",
        )
        .bind(operation_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(Self::db_error)?;

        if matches!(status.as_str(), "SUCCEEDED" | "FAILED" | "DECLINED") {
            return Ok(());
        }

        sqlx::query(
            "UPDATE provider_operations
             SET status = 'UNKNOWN', next_check_at = now() + interval '2 seconds'
             WHERE id = $1",
        )
        .bind(operation_id)
        .execute(&mut **tx)
        .await
        .map_err(Self::db_error)?;

        if let Some(attempt_id) = attempt_id {
            let intent_id: Option<String> =
                sqlx::query_scalar("SELECT payment_intent_id FROM payment_attempts WHERE id = $1")
                    .bind(&attempt_id)
                    .fetch_optional(&mut **tx)
                    .await
                    .map_err(Self::db_error)?;
            if let Some(intent_id) = intent_id
                && let Some(intent) =
                    PgPaymentRepository::lock_intent(tx, &job.request.merchant_ref, &intent_id)
                        .await?
            {
                let current_status: Option<String> =
                    sqlx::query_scalar("SELECT status FROM payment_attempts WHERE id = $1")
                        .bind(&attempt_id)
                        .fetch_optional(&mut **tx)
                        .await
                        .map_err(Self::db_error)?;
                if current_status
                    .as_deref()
                    .and_then(PaymentAttemptStatus::from_db)
                    .is_some_and(|current| {
                        matches!(
                            current,
                            PaymentAttemptStatus::Created
                                | PaymentAttemptStatus::Submitted
                                | PaymentAttemptStatus::Unknown
                        )
                    })
                {
                    PgPaymentRepository::apply_attempt_status(
                        tx,
                        &intent_id,
                        &attempt_id,
                        &intent,
                        PaymentAttemptStatus::Unknown,
                    )
                    .await?;
                }
            }
        }
        if let Some(refund_id) = refund_id {
            sqlx::query(
                "UPDATE refunds SET status = 'PROCESSING', updated_at = now()
                 WHERE id = $1 AND status = 'REQUESTED'",
            )
            .bind(refund_id)
            .execute(&mut **tx)
            .await
            .map_err(Self::db_error)?;
        }
        if let Some(settlement_id) = settlement_id {
            sqlx::query(
                "UPDATE settlements SET status = 'PROCESSING', updated_at = now()
                 WHERE id = $1 AND status = 'REQUESTED'",
            )
            .bind(settlement_id)
            .execute(&mut **tx)
            .await
            .map_err(Self::db_error)?;
        }
        if let Some(payout_id) = payout_id {
            sqlx::query(
                "UPDATE payouts SET status = 'PROCESSING', updated_at = now()
                 WHERE id = $1 AND status = 'REQUESTED'",
            )
            .bind(payout_id)
            .execute(&mut **tx)
            .await
            .map_err(Self::db_error)?;
        }
        Ok(())
    }

    fn db_error(error: sqlx::Error) -> CoreRepositoryError {
        map_sqlx_error(error, None)
    }
}

fn next_state_for_db(_next: &str, _current: &str) -> &'static str {
    // provider_jobs only has READY, LEASED, DONE and DEAD; retry waits are represented by READY with available_at.
    match _next {
        "DONE" => "DONE",
        _ => "READY",
    }
}
