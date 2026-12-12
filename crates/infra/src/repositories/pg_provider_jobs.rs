use fluxpay_core::{
    application::errors::CoreRepositoryError,
    domain::payment::{CaptureMode, PaymentAttemptStatus, PaymentMethod},
};
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, types::Json};
use ulid::Ulid;

use super::{map_sqlx_error, pg_payment_repo::PgPaymentRepository};
use crate::provider_routing::ProviderRouting;

#[derive(Serialize, Deserialize)]
pub(crate) struct ChargeRequest {
    pub operation_id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub merchant_ref: String,
    pub amount: i64,
    pub currency: String,
    pub method: String,
}

#[derive(Deserialize)]
pub struct ChargeReceipt {
    #[serde(flatten)]
    pub(crate) request: ChargeRequest,
    pub(crate) status: String,
    pub(crate) provider_ref: String,
    pub(crate) version: i32,
}

#[derive(sqlx::FromRow)]
pub struct ClaimedCharge {
    pub(crate) provider_id: String,
    pub(crate) provider_origin: String,
    pub(crate) request: Json<ChargeRequest>,
    pub(crate) exhausted: bool,
    lease_token: String,
    attempts: i32,
    intent_id: String,
    attempt_id: String,
}

pub struct PgProviderJobs(PgPool);

#[derive(Debug, thiserror::Error)]
pub enum EnqueueChargeError {
    #[error("payment intent not found")]
    NotFound,
    #[error("only automatic card charges are supported")]
    UnsupportedCaptureMode,
    #[error("no eligible provider for an automatic card charge")]
    NoProvider,
    #[error(transparent)]
    Repository(#[from] CoreRepositoryError),
}

impl PgProviderJobs {
    pub fn new(pool: PgPool) -> Self {
        Self(pool)
    }

    pub async fn enqueue_charge(
        &self,
        routing: &ProviderRouting,
        merchant_id: &str,
        intent_id: &str,
    ) -> Result<String, EnqueueChargeError> {
        let mut tx = self.0.begin().await.map_err(Self::db_error)?;
        let intent = PgPaymentRepository::lock_intent(&mut tx, merchant_id, intent_id)
            .await?
            .ok_or(EnqueueChargeError::NotFound)?;

        let (amount, currency, capture_mode): (i64, String, String) = sqlx::query_as(
            "SELECT amount, currency, capture_mode FROM payment_intents WHERE id = $1",
        )
        .bind(intent_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(Self::db_error)?;
        if capture_mode != CaptureMode::Automatic.as_str() {
            return Err(EnqueueChargeError::UnsupportedCaptureMode);
        }
        let route = routing
            .select(PaymentMethod::CardTest, CaptureMode::Automatic)
            .ok_or(EnqueueChargeError::NoProvider)?;

        let attempt_id = PgPaymentRepository::insert_attempt(&mut tx, intent_id, &intent).await?;
        let operation_id = Ulid::generate().to_string();
        let request = ChargeRequest {
            operation_id: operation_id.clone(),
            kind: "CHARGE".into(),
            merchant_ref: merchant_id.into(),
            amount,
            currency,
            method: "CARD_TEST".into(),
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

        sqlx::query("INSERT INTO provider_jobs (operation_id) VALUES ($1)")
            .bind(&operation_id)
            .execute(&mut *tx)
            .await
            .map_err(Self::db_error)?;

        tx.commit().await.map_err(Self::db_error)?;

        Ok(operation_id)
    }

    pub async fn claim(&self) -> Result<Option<ClaimedCharge>, CoreRepositoryError> {
        sqlx::query_as(
            "WITH picked AS (
                SELECT operation_id, attempts FROM provider_jobs
                WHERE (state = 'READY' AND available_at <= now())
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
                       picked.attempts >= 5 AS exhausted",
        )
        .bind(Ulid::generate().to_string())
        .fetch_optional(&self.0)
        .await
        .map_err(Self::db_error)
    }

    pub async fn finish(
        &self,
        job: &ClaimedCharge,
        receipt: Option<ChargeReceipt>,
    ) -> Result<bool, CoreRepositoryError> {
        let receipt = receipt.filter(|receipt| receipt.matches(&job.request));
        let (job_state, operation_status, attempt_status) = if receipt.is_some() {
            ("DONE", "SUCCEEDED", PaymentAttemptStatus::Captured)
        } else {
            let state = if job.attempts == 5 { "DEAD" } else { "READY" };
            (state, "UNKNOWN", PaymentAttemptStatus::Unknown)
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

        tx.commit().await.map_err(Self::db_error)?;

        Ok(true)
    }

    fn db_error(error: sqlx::Error) -> CoreRepositoryError {
        map_sqlx_error(error, None)
    }
}

impl ChargeReceipt {
    fn matches(&self, request: &ChargeRequest) -> bool {
        self.status == "SUCCEEDED"
            && self.version == 1
            && self.provider_ref.parse::<Ulid>().is_ok()
            && self.request.operation_id == request.operation_id
            && self.request.kind == request.kind
            && self.request.merchant_ref == request.merchant_ref
            && self.request.amount == request.amount
            && self.request.currency == request.currency
            && self.request.method == request.method
    }
}
