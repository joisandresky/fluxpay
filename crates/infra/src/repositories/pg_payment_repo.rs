use fluxpay_core::{
    application::{errors::CoreRepositoryError, ports::payment_repo::PaymentRepository},
    domain::{
        api_key::ApiKey,
        payment::{
            INITIAL_PAYMENT_STATUS, INITIAL_PAYMENT_VERSION, NewPaymentIntent, PaymentCreated,
        },
    },
};
use sha2::{Digest, Sha256};
use sqlx::PgPool;

use super::map_sqlx_error;
use crate::security::payment_replay::PaymentReplayCipher;

const CREATE_PAYMENT: &str = "payments:create";

pub struct PgPaymentRepository {
    pool: PgPool,
    replay_cipher: PaymentReplayCipher,
}

impl PgPaymentRepository {
    pub fn new(pool: PgPool, replay_key: [u8; 32]) -> Self {
        Self {
            pool,
            replay_cipher: PaymentReplayCipher::new(replay_key),
        }
    }
}

#[async_trait::async_trait]
impl PaymentRepository for PgPaymentRepository {
    async fn create_with_checkout(
        &self,
        key: &ApiKey,
        idempotency_key: &str,
        intent: &NewPaymentIntent,
        checkout_id: &str,
        token_hash: &str,
        checkout_url: String,
    ) -> Result<Option<PaymentCreated>, CoreRepositoryError> {
        let request = &intent.request;
        let canonical_request =
            serde_json::to_vec(request).map_err(|_| CoreRepositoryError::Unexpected)?;
        let fingerprint = Sha256::digest(&canonical_request);
        let mut tx = self
            .pool
            .begin_with("BEGIN ISOLATION LEVEL READ COMMITTED")
            .await
            .map_err(|error| map_sqlx_error(error, None))?;

        let authorized = sqlx::query_scalar!(
            r#"
            SELECT k.id
            FROM api_keys AS k
            JOIN merchants AS m ON m.id = k.merchant_id
            WHERE m.id = $1 AND k.id = $2
              AND m.deleted_at IS NULL AND k.revoked_at IS NULL
              AND 'payments:write' = ANY(k.scopes)
            FOR SHARE OF m, k
            "#,
            key.merchant_id,
            key.id,
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(|error| map_sqlx_error(error, None))?;
        if authorized.is_none() {
            return Ok(None);
        }

        let claim = sqlx::query!(
            r#"
            INSERT INTO idempotency_records (id, merchant_id, operation, key, request_fingerprint)
            VALUES ($1, $2, $3, $4, $5)
            ON CONFLICT (merchant_id, operation, key) DO NOTHING
            "#,
            intent.id,
            key.merchant_id,
            CREATE_PAYMENT,
            idempotency_key,
            &fingerprint[..],
        )
        .execute(&mut *tx)
        .await
        .map_err(|error| map_sqlx_error(error, None))?;
        if claim.rows_affected() == 0 {
            let record = sqlx::query!(
                r#"
                SELECT id, request_fingerprint, encrypted_response
                FROM idempotency_records
                WHERE merchant_id = $1 AND operation = $2 AND key = $3
                "#,
                key.merchant_id,
                CREATE_PAYMENT,
                idempotency_key,
            )
            .fetch_one(&mut *tx)
            .await
            .map_err(|error| map_sqlx_error(error, None))?;
            if record.request_fingerprint.as_slice() != &fingerprint[..] {
                return Err(CoreRepositoryError::IdempotencyConflict);
            }
            let ciphertext = record
                .encrypted_response
                .ok_or(CoreRepositoryError::Unexpected)?;
            let response = self.replay_cipher.decrypt(&record.id, ciphertext)?;
            tx.commit()
                .await
                .map_err(|error| map_sqlx_error(error, None))?;
            return Ok(Some(response));
        }

        let expires_at = sqlx::query_scalar!(
            r#"
            INSERT INTO payment_intents (
                id, merchant_id, order_ref, amount, currency, capture_mode,
                description, status, version, expires_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
            RETURNING expires_at
            "#,
            intent.id,
            key.merchant_id,
            request.order_ref,
            request.amount,
            request.currency.as_str(),
            request.capture_mode.as_str(),
            request.description,
            INITIAL_PAYMENT_STATUS,
            INITIAL_PAYMENT_VERSION,
            intent.expires_at,
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(|error| map_sqlx_error(error, Some("payment_intents_merchant_order_key")))?;
        sqlx::query!(
            "INSERT INTO checkout_sessions (id, payment_intent_id, token_hash, expires_at) VALUES ($1, $2, $3, $4)",
            checkout_id, intent.id, token_hash, expires_at,
        )
        .execute(&mut *tx)
        .await
        .map_err(|error| map_sqlx_error(error, None))?;

        let response = PaymentCreated {
            id: intent.id.clone(),
            order_ref: request.order_ref.clone(),
            amount: request.amount,
            currency: request.currency,
            capture_mode: request.capture_mode,
            status: INITIAL_PAYMENT_STATUS.to_owned(),
            checkout_url,
            expires_at,
            version: INITIAL_PAYMENT_VERSION,
        };
        let ciphertext = self.replay_cipher.encrypt(&intent.id, &response)?;
        sqlx::query!(
            "UPDATE idempotency_records SET encrypted_response = $2 WHERE id = $1",
            intent.id,
            &ciphertext,
        )
        .execute(&mut *tx)
        .await
        .map_err(|error| map_sqlx_error(error, None))?;

        tx.commit()
            .await
            .map_err(|error| map_sqlx_error(error, None))?;
        Ok(Some(response))
    }
}
