use fluxpay_core::{
    application::errors::CoreRepositoryError,
    domain::payment::{
        CaptureMode, PaymentAttemptStatus, PaymentClosure, PaymentMethod, PaymentStatus,
    },
};
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Postgres, Transaction, types::Json};
use ulid::Ulid;

use super::{
    map_sqlx_error,
    pg_payment_repo::{LockedIntent, PgPaymentRepository},
};
use crate::provider_routing::ProviderRouting;

#[derive(Serialize, Deserialize)]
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
}

#[derive(Deserialize)]
pub struct OperationReceipt {
    #[serde(flatten)]
    pub(crate) request: OperationRequest,
    pub(crate) status: String,
    pub(crate) provider_ref: String,
    pub(crate) version: i32,
}

#[derive(sqlx::FromRow)]
pub struct ClaimedOperation {
    pub(crate) provider_id: String,
    pub(crate) provider_origin: String,
    pub(crate) request: Json<OperationRequest>,
    pub(crate) inquiry: bool,
    lease_token: String,
    attempts: i32,
    intent_id: String,
    attempt_id: String,
}

pub struct PgProviderJobs(PgPool);

#[derive(Debug, thiserror::Error)]
pub enum EnqueuePaymentError {
    #[error("payment intent not found")]
    NotFound,
    #[error("unsupported capture mode")]
    UnsupportedCaptureMode,
    #[error("no eligible provider for this card operation")]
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
        let intent = PgPaymentRepository::lock_intent(&mut tx, merchant_id, intent_id)
            .await?
            .ok_or(EnqueuePaymentError::NotFound)?;

        let (amount, currency, capture_mode): (i64, String, String) = sqlx::query_as(
            "SELECT amount, currency, capture_mode FROM payment_intents WHERE id = $1",
        )
        .bind(intent_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(Self::db_error)?;
        let (mode, operation) = match capture_mode.as_str() {
            "AUTOMATIC" => (CaptureMode::Automatic, "CHARGE"),
            "MANUAL" => (CaptureMode::Manual, "AUTHORIZE"),
            _ => return Err(EnqueuePaymentError::UnsupportedCaptureMode),
        };
        let route = routing
            .select(PaymentMethod::CardTest, mode)
            .ok_or(EnqueuePaymentError::NoProvider)?;

        let attempt_id = PgPaymentRepository::insert_attempt(&mut tx, intent_id, &intent).await?;
        let operation_id = Ulid::generate().to_string();
        let request = OperationRequest {
            operation_id: operation_id.clone(),
            kind: operation.into(),
            merchant_ref: merchant_id.into(),
            amount,
            currency,
            method: "CARD_TEST".into(),
            authorization_ref: None,
        };

        sqlx::query(
            "INSERT INTO provider_operations
             (id, attempt_id, provider_id, provider_origin, routing_version, routing_reason, request)
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(&operation_id)
        .bind(&attempt_id)
        .bind(&route.provider.id)
        .bind(&route.provider.base_url)
        .bind(i64::from(route.config_version))
        .bind(route.reason)
        .bind(Json(request))
        .execute(&mut *tx)
        .await
        .map_err(Self::db_error)?;

        Self::insert_job(&mut tx, &operation_id).await?;

        tx.commit().await.map_err(Self::db_error)?;

        Ok(operation_id)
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

    async fn enqueue_follow_up(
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
        Self::insert_job(tx, &operation_id).await?;

        Ok(operation_id)
    }

    async fn insert_job(
        tx: &mut Transaction<'_, Postgres>,
        operation_id: &str,
    ) -> Result<(), CoreRepositoryError> {
        sqlx::query("INSERT INTO provider_jobs (operation_id) VALUES ($1)")
            .bind(operation_id)
            .execute(&mut **tx)
            .await
            .map_err(Self::db_error)?;
        Ok(())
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
             JOIN payment_attempts AS attempt ON attempt.id = op.attempt_id
             WHERE job.operation_id = picked.operation_id
             RETURNING op.provider_id, op.provider_origin, op.request, op.attempt_id,
                       attempt.payment_intent_id AS intent_id, job.lease_token, job.attempts,
                       picked.attempts > 0 AS inquiry",
        )
        .bind(Ulid::generate().to_string())
        .fetch_optional(&self.0)
        .await
        .map_err(Self::db_error)
    }

    pub async fn finish(
        &self,
        job: &ClaimedOperation,
        receipt: Option<OperationReceipt>,
    ) -> Result<bool, CoreRepositoryError> {
        let receipt = receipt.filter(|receipt| receipt.matches(&job.request));
        let (job_state, operation_status, attempt_status) = if receipt.is_some() {
            let status = match job.request.kind.as_str() {
                "CHARGE" | "CAPTURE" => PaymentAttemptStatus::Captured,
                "AUTHORIZE" => PaymentAttemptStatus::Authorized,
                "VOID" => PaymentAttemptStatus::Voided,
                _ => return Err(CoreRepositoryError::Unexpected),
            };
            ("DONE", "SUCCEEDED", status)
        } else {
            ("READY", "UNKNOWN", PaymentAttemptStatus::Unknown)
        };

        let mut tx = self.0.begin().await.map_err(Self::db_error)?;
        let intent =
            PgPaymentRepository::lock_intent(&mut tx, &job.request.merchant_ref, &job.intent_id)
                .await?
                .ok_or(CoreRepositoryError::Unexpected)?;

        let owned = sqlx::query(
            "UPDATE provider_jobs
             SET state = $3, lease_token = NULL, lease_until = NULL,
                 available_at = clock_timestamp() + make_interval(secs => $4)
             WHERE operation_id = $1 AND lease_token = $2 AND state = 'LEASED'
               AND lease_until > clock_timestamp()",
        )
        .bind(&job.request.operation_id)
        .bind(&job.lease_token)
        .bind(job_state)
        .bind(f64::from(1 << job.attempts))
        .execute(&mut *tx)
        .await
        .map_err(Self::db_error)?;
        if owned.rows_affected() == 0 {
            return Ok(false);
        }

        sqlx::query(
            "UPDATE provider_operations
             SET status = $2, provider_ref = $3, provider_version = $4 WHERE id = $1",
        )
        .bind(&job.request.operation_id)
        .bind(operation_status)
        .bind(receipt.as_ref().map(|result| &result.provider_ref))
        .bind(receipt.as_ref().map(|result| result.version))
        .execute(&mut *tx)
        .await
        .map_err(Self::db_error)?;

        PgPaymentRepository::apply_attempt_status(
            &mut tx,
            &job.intent_id,
            &job.attempt_id,
            &intent,
            attempt_status,
        )
        .await?
        .ok_or(CoreRepositoryError::Unexpected)?;

        if attempt_status == PaymentAttemptStatus::Authorized
            && intent.requested_closure()?.is_some()
        {
            let authorized = PgPaymentRepository::lock_intent(
                &mut tx,
                &job.request.merchant_ref,
                &job.intent_id,
            )
            .await?
            .ok_or(CoreRepositoryError::Unexpected)?;
            Self::enqueue_follow_up(&mut tx, &job.intent_id, &authorized, "VOID").await?;
        }

        tx.commit().await.map_err(Self::db_error)?;

        Ok(true)
    }

    fn db_error(error: sqlx::Error) -> CoreRepositoryError {
        map_sqlx_error(error, None)
    }
}

impl OperationReceipt {
    fn matches(&self, request: &OperationRequest) -> bool {
        self.status == "SUCCEEDED"
            && self.version == 1
            && self.provider_ref.parse::<Ulid>().is_ok()
            && self.request.operation_id == request.operation_id
            && self.request.kind == request.kind
            && self.request.merchant_ref == request.merchant_ref
            && self.request.amount == request.amount
            && self.request.currency == request.currency
            && self.request.method == request.method
            && self.request.authorization_ref == request.authorization_ref
    }
}
