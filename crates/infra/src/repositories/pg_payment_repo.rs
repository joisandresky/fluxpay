use chrono::{DateTime, Utc};
use fluxpay_core::{
    application::{errors::CoreRepositoryError, ports::payment_repo::PaymentRepository},
    domain::{
        api_key::ApiKey,
        payment::{INITIAL_PAYMENT_STATUS, INITIAL_PAYMENT_VERSION, NewPaymentIntent},
    },
};
use sqlx::PgPool;

use super::map_sqlx_error;

pub struct PgPaymentRepository(pub PgPool);

#[async_trait::async_trait]
impl PaymentRepository for PgPaymentRepository {
    async fn create_with_checkout(
        &self,
        key: &ApiKey,
        intent: &NewPaymentIntent,
        checkout_id: &str,
        token_hash: &str,
    ) -> Result<Option<DateTime<Utc>>, CoreRepositoryError> {
        let mut tx = self
            .0
            .begin()
            .await
            .map_err(|error| map_sqlx_error(error, None))?;
        let request = &intent.request;
        let expires_at = sqlx::query_scalar!(
            r#"
            INSERT INTO payment_intents (
                id, merchant_id, order_ref, amount, currency, capture_mode,
                description, status, version, expires_at
            )
            SELECT $1, m.id, $4, $5, $6, $7, $8, $9, $10, $11
            FROM merchants AS m
            JOIN api_keys AS k ON k.merchant_id = m.id
            WHERE m.id = $2 AND k.id = $3
              AND m.deleted_at IS NULL AND k.revoked_at IS NULL
              AND 'payments:write' = ANY(k.scopes)
            FOR SHARE OF m, k
            RETURNING expires_at
            "#,
            intent.id,
            key.merchant_id,
            key.id,
            request.order_ref,
            request.amount,
            request.currency.as_str(),
            request.capture_mode.as_str(),
            request.description,
            INITIAL_PAYMENT_STATUS,
            INITIAL_PAYMENT_VERSION,
            intent.expires_at,
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(|error| map_sqlx_error(error, Some("payment_intents_merchant_order_key")))?;
        let Some(expires_at) = expires_at else {
            return Ok(None);
        };

        sqlx::query!(
            "INSERT INTO checkout_sessions (id, payment_intent_id, token_hash, expires_at) VALUES ($1, $2, $3, $4)",
            checkout_id, intent.id, token_hash, expires_at,
        )
        .execute(&mut *tx)
        .await
        .map_err(|error| map_sqlx_error(error, None))?;

        tx.commit()
            .await
            .map_err(|error| map_sqlx_error(error, None))?;
        Ok(Some(expires_at))
    }
}
