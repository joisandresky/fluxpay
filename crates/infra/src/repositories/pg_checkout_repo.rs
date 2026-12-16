use fluxpay_core::{
    application::{
        errors::CoreRepositoryError,
        ports::checkout_repo::{CheckoutConfirmationError, CheckoutRepository},
    },
    domain::{
        checkout::{CheckoutAcceptance, CheckoutInfo},
        payment::PaymentMethod,
    },
};
use sqlx::PgPool;

use super::{
    map_sqlx_error,
    pg_provider_jobs::{EnqueuePaymentError, PgProviderJobs},
};
use crate::provider_routing::ProviderRouting;

pub struct PgCheckoutRepository {
    pool: PgPool,
    routing: std::sync::Arc<ProviderRouting>,
}

impl PgCheckoutRepository {
    pub fn new(pool: PgPool, routing: std::sync::Arc<ProviderRouting>) -> Self {
        Self { pool, routing }
    }
}

#[derive(sqlx::FromRow)]
struct CheckoutRow {
    merchant_id: String,
    order_ref: String,
    amount: i64,
    currency: String,
    capture_mode: String,
    status: String,
    expires_at: chrono::DateTime<chrono::Utc>,
    method: Option<String>,
    reference: Option<String>,
}

impl From<CheckoutRow> for CheckoutInfo {
    fn from(row: CheckoutRow) -> Self {
        Self {
            merchant_id: row.merchant_id,
            order_ref: row.order_ref,
            amount: row.amount,
            currency: row.currency,
            capture_mode: row.capture_mode,
            status: row.status,
            expires_at: row.expires_at,
            method: row.method,
            reference: row.reference,
        }
    }
}

#[async_trait::async_trait]
impl CheckoutRepository for PgCheckoutRepository {
    async fn find(&self, token_hash: &str) -> Result<Option<CheckoutInfo>, CoreRepositoryError> {
        sqlx::query_as::<_, CheckoutRow>(
            "SELECT intent.merchant_id, intent.order_ref, intent.amount, intent.currency, intent.capture_mode,
                    intent.status, least(intent.expires_at, checkout.expires_at) AS expires_at,
                    op.request->>'method' AS method,
                    CASE WHEN op.request->>'method' IN ('VA_TEST', 'QR_TEST') THEN op.id END AS reference
             FROM checkout_sessions checkout JOIN payment_intents intent ON intent.id = checkout.payment_intent_id
             LEFT JOIN LATERAL (
                SELECT op.id, op.request FROM provider_operations op
                JOIN payment_attempts attempt ON attempt.id = op.attempt_id
                WHERE attempt.payment_intent_id = intent.id AND op.request->>'type' = 'CHARGE'
                ORDER BY attempt.created_at DESC, attempt.id DESC LIMIT 1
             ) op ON true
             WHERE checkout.token_hash = $1 AND checkout.revoked_at IS NULL AND checkout.expires_at > now()",
        )
        .bind(token_hash)
        .fetch_optional(&self.pool)
        .await
        .map(|row| row.map(CheckoutInfo::from))
        .map_err(|error| map_sqlx_error(error, None))
    }

    async fn confirm(
        &self,
        token_hash: &str,
        method: PaymentMethod,
    ) -> Result<CheckoutAcceptance, CheckoutConfirmationError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|error| map_sqlx_error(error, None))?;
        let (merchant_id, intent_id): (String, String) = sqlx::query_as(
            "SELECT intent.merchant_id, intent.id
             FROM checkout_sessions checkout JOIN payment_intents intent ON intent.id = checkout.payment_intent_id
             WHERE checkout.token_hash = $1 AND checkout.revoked_at IS NULL AND checkout.expires_at > clock_timestamp()
             FOR UPDATE OF checkout",
        )
        .bind(token_hash)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|error| map_sqlx_error(error, None))?
        .ok_or(CheckoutConfirmationError::NotFound)?;

        let (attempt_id, _) =
            PgProviderJobs::enqueue(&mut tx, &self.routing, &merchant_id, &intent_id, method)
                .await
                .map_err(|error| match error {
                    EnqueuePaymentError::NotFound => CheckoutConfirmationError::NotFound,
                    EnqueuePaymentError::UnsupportedCaptureMode => {
                        CheckoutConfirmationError::InvalidMethod
                    }
                    EnqueuePaymentError::NoProvider => CheckoutConfirmationError::NoProvider,
                    EnqueuePaymentError::Repository(error) => error.into(),
                })?;
        tx.commit()
            .await
            .map_err(|error| map_sqlx_error(error, None))?;

        Ok(CheckoutAcceptance {
            attempt_id,
            status: "PROCESSING",
        })
    }
}
