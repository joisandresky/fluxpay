use chrono::{DateTime, Utc};
use fluxpay_core::{
    application::{errors::CoreRepositoryError, ports::payment_repo::PaymentRepository},
    domain::{
        ledger::{PaymentAttemptView, RefundTotals, SettlementSummary},
        payment::{
            INITIAL_PAYMENT_STATUS, INITIAL_PAYMENT_VERSION, NewPaymentIntent,
            PaymentAttemptStatus, PaymentClosure, PaymentCreated, PaymentCreationActor,
            PaymentDetail, PaymentDetails, PaymentFilters, PaymentStatus,
        },
    },
};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Postgres, Transaction};
use ulid::Ulid;

use super::map_sqlx_error;
use crate::{events::append_outbox, security::payment_replay::PaymentReplayCipher};

const CREATE_PAYMENT: &str = "payments:create";

pub struct PgPaymentRepository {
    pool: PgPool,
    replay_cipher: PaymentReplayCipher,
}

impl PgPaymentRepository {
    pub fn new(pool: PgPool, replay_key: [u8; 32]) -> Self {
        Self::new_with_previous_keys(pool, replay_key, &[])
    }

    pub fn new_with_previous_keys(
        pool: PgPool,
        replay_key: [u8; 32],
        previous_keys: &[[u8; 32]],
    ) -> Self {
        Self {
            pool,
            replay_cipher: PaymentReplayCipher::new_with_previous(replay_key, previous_keys),
        }
    }

    pub(crate) async fn lock_intent(
        tx: &mut Transaction<'_, Postgres>,
        merchant_id: &str,
        intent_id: &str,
    ) -> Result<Option<LockedIntent>, CoreRepositoryError> {
        sqlx::query_as(
            "SELECT id, amount, currency, status, closure_requested, expires_at
             FROM payment_intents
             WHERE merchant_id = $1 AND id = $2 FOR UPDATE",
        )
        .bind(merchant_id)
        .bind(intent_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(|error| map_sqlx_error(error, None))
    }

    async fn update_intent_status(
        tx: &mut Transaction<'_, Postgres>,
        intent_id: &str,
        status: PaymentStatus,
    ) -> Result<(), CoreRepositoryError> {
        sqlx::query(
            "UPDATE payment_intents SET status = $2, version = version + 1
             WHERE id = $1",
        )
        .bind(intent_id)
        .bind(status.as_str())
        .execute(&mut **tx)
        .await
        .map_err(|error| map_sqlx_error(error, None))?;
        Ok(())
    }

    pub(crate) async fn insert_attempt(
        tx: &mut Transaction<'_, Postgres>,
        intent_id: &str,
        intent: &LockedIntent,
    ) -> Result<String, CoreRepositoryError> {
        if intent.status()? != PaymentStatus::RequiresPayment
            || intent.requested_closure()?.is_some()
        {
            return Err(CoreRepositoryError::Conflict);
        }

        let attempt_id = Ulid::generate().to_string();
        sqlx::query(
            "INSERT INTO payment_attempts (id, payment_intent_id, status) VALUES ($1, $2, $3)",
        )
        .bind(&attempt_id)
        .bind(intent_id)
        .bind(PaymentAttemptStatus::Created.as_str())
        .execute(&mut **tx)
        .await
        .map_err(|error| map_sqlx_error(error, Some("payment_attempts_one_active_idx")))?;

        Self::update_intent_status(tx, intent_id, PaymentStatus::Processing).await?;

        Ok(attempt_id)
    }

    pub(crate) async fn apply_attempt_status(
        tx: &mut Transaction<'_, Postgres>,
        intent_id: &str,
        attempt_id: &str,
        intent: &LockedIntent,
        status: PaymentAttemptStatus,
    ) -> Result<Option<()>, CoreRepositoryError> {
        let current: Option<String> = sqlx::query_scalar(
            "SELECT status FROM payment_attempts WHERE payment_intent_id = $1 AND id = $2",
        )
        .bind(intent_id)
        .bind(attempt_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(|error| map_sqlx_error(error, None))?;
        let Some(current) = current else {
            return Ok(None);
        };
        let current =
            PaymentAttemptStatus::from_db(&current).ok_or(CoreRepositoryError::Unexpected)?;
        let intent_status = intent.status()?;
        let next_intent = current
            .transition(intent_status, status, intent.requested_closure()?)
            .ok_or(CoreRepositoryError::Conflict)?;

        if current != status {
            sqlx::query(
                "UPDATE payment_attempts SET status = $2, updated_at = now() WHERE id = $1",
            )
            .bind(attempt_id)
            .bind(status.as_str())
            .execute(&mut **tx)
            .await
            .map_err(|error| map_sqlx_error(error, Some("payment_attempts_one_captured_idx")))?;
        }
        if next_intent != intent_status {
            Self::update_intent_status(tx, intent_id, next_intent).await?;
        }

        Ok(Some(()))
    }

    pub(crate) async fn apply_closure_request(
        tx: &mut Transaction<'_, Postgres>,
        intent_id: &str,
        intent: &LockedIntent,
        closure: PaymentClosure,
    ) -> Result<(), CoreRepositoryError> {
        let requested_status = closure.status();
        let status = intent.status()?;
        if status == requested_status {
            return Ok(());
        }
        if let PaymentClosure::Expire = closure
            && intent.expires_at > Utc::now()
        {
            return Err(CoreRepositoryError::Conflict);
        }

        match status {
            PaymentStatus::RequiresPayment => {
                Self::update_intent_status(tx, intent_id, requested_status).await?;
            }
            PaymentStatus::Processing | PaymentStatus::Authorized => {
                if let Some(existing) = intent.closure_requested.as_deref() {
                    return if existing == requested_status.as_str() {
                        Ok(())
                    } else {
                        Err(CoreRepositoryError::Conflict)
                    };
                }
                sqlx::query("UPDATE payment_intents SET closure_requested = $2 WHERE id = $1")
                    .bind(intent_id)
                    .bind(requested_status.as_str())
                    .execute(&mut **tx)
                    .await
                    .map_err(|error| map_sqlx_error(error, None))?;
            }
            _ => return Err(CoreRepositoryError::Conflict),
        }

        Ok(())
    }
}

#[derive(sqlx::FromRow)]
pub(crate) struct LockedIntent {
    pub(crate) id: String,
    pub(crate) amount: i64,
    pub(crate) currency: String,
    status: String,
    closure_requested: Option<String>,
    expires_at: DateTime<Utc>,
}

impl LockedIntent {
    pub(crate) fn status(&self) -> Result<PaymentStatus, CoreRepositoryError> {
        PaymentStatus::from_db(&self.status).ok_or(CoreRepositoryError::Unexpected)
    }

    pub(crate) fn requested_closure(&self) -> Result<Option<PaymentClosure>, CoreRepositoryError> {
        match self.closure_requested.as_deref() {
            Some("CANCELED") => Ok(Some(PaymentClosure::Cancel)),
            Some("EXPIRED") => Ok(Some(PaymentClosure::Expire)),
            None if self.expires_at <= Utc::now() => Ok(Some(PaymentClosure::Expire)),
            None => Ok(None),
            Some(_) => Err(CoreRepositoryError::Unexpected),
        }
    }
}

#[async_trait::async_trait]
impl PaymentRepository for PgPaymentRepository {
    async fn start_attempt(
        &self,
        merchant_id: &str,
        intent_id: &str,
    ) -> Result<Option<String>, CoreRepositoryError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|error| map_sqlx_error(error, None))?;

        let Some(intent) = Self::lock_intent(&mut tx, merchant_id, intent_id).await? else {
            return Ok(None);
        };

        let attempt_id = Self::insert_attempt(&mut tx, intent_id, &intent).await?;
        tx.commit()
            .await
            .map_err(|error| map_sqlx_error(error, None))?;

        Ok(Some(attempt_id))
    }

    async fn record_attempt_status(
        &self,
        merchant_id: &str,
        intent_id: &str,
        attempt_id: &str,
        status: PaymentAttemptStatus,
    ) -> Result<Option<()>, CoreRepositoryError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|error| map_sqlx_error(error, None))?;

        let Some(intent) = Self::lock_intent(&mut tx, merchant_id, intent_id).await? else {
            return Ok(None);
        };

        if Self::apply_attempt_status(&mut tx, intent_id, attempt_id, &intent, status)
            .await?
            .is_none()
        {
            return Ok(None);
        }

        tx.commit()
            .await
            .map_err(|error| map_sqlx_error(error, None))?;
        Ok(Some(()))
    }

    async fn request_closure(
        &self,
        merchant_id: &str,
        intent_id: &str,
        closure: PaymentClosure,
    ) -> Result<Option<()>, CoreRepositoryError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|error| map_sqlx_error(error, None))?;

        let Some(intent) = Self::lock_intent(&mut tx, merchant_id, intent_id).await? else {
            return Ok(None);
        };

        Self::apply_closure_request(&mut tx, intent_id, &intent, closure).await?;

        tx.commit()
            .await
            .map_err(|error| map_sqlx_error(error, None))?;
        Ok(Some(()))
    }

    async fn find(
        &self,
        merchant_id: &str,
        id: &str,
    ) -> Result<Option<PaymentDetails>, CoreRepositoryError> {
        sqlx::query_as!(
            PaymentDetails,
            r#"
            SELECT id, order_ref, amount, currency, capture_mode, description,
                   status, version, created_at, expires_at
            FROM payment_intents
            WHERE merchant_id = $1 AND id = $2
            "#,
            merchant_id,
            id,
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(|error| map_sqlx_error(error, None))
    }

    async fn find_detail(
        &self,
        merchant_id: &str,
        id: &str,
    ) -> Result<Option<PaymentDetail>, CoreRepositoryError> {
        let Some(payment) = self.find(merchant_id, id).await? else {
            return Ok(None);
        };

        let attempts: Vec<(String, String, DateTime<Utc>, DateTime<Utc>)> = sqlx::query_as(
            "SELECT id, status, created_at, updated_at
             FROM payment_attempts WHERE payment_intent_id = $1
             ORDER BY created_at, id",
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await
        .map_err(|error| map_sqlx_error(error, None))?;
        let attempts = attempts
            .into_iter()
            .map(|(id, status, created_at, updated_at)| PaymentAttemptView {
                id,
                status,
                created_at,
                updated_at,
            })
            .collect();

        let (reserved, succeeded, failed): (i64, i64, i64) = sqlx::query_as(
            "SELECT COALESCE(SUM(amount) FILTER (WHERE status IN ('REQUESTED', 'PROCESSING')), 0)::bigint,
                    COALESCE(SUM(amount) FILTER (WHERE status = 'SUCCEEDED'), 0)::bigint,
                    COALESCE(SUM(amount) FILTER (WHERE status = 'FAILED'), 0)::bigint
             FROM refunds WHERE payment_intent_id = $1 AND merchant_id = $2",
        )
        .bind(id)
        .bind(merchant_id)
        .fetch_one(&self.pool)
        .await
        .map_err(|error| map_sqlx_error(error, None))?;

        let allocation: Option<(String, i64, i64, i64, i64, i64)> = sqlx::query_as(
            "SELECT settlement_state, gross_amount, refunded_before_settlement,
                    settled_amount, fee_amount, net_amount
             FROM capture_allocations
             WHERE payment_intent_id = $1 AND merchant_id = $2",
        )
        .bind(id)
        .bind(merchant_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|error| map_sqlx_error(error, None))?;

        let refundable_amount = match &allocation {
            Some((state, gross_amount, _, _, _, _)) if state == "PENDING" || state == "SETTLED" => {
                let remaining =
                    i128::from(*gross_amount) - i128::from(reserved) - i128::from(succeeded);
                i64::try_from(remaining.max(0)).unwrap_or(0)
            }
            _ => 0,
        };
        let settlement_summary = allocation.map(
            |(
                settlement_state,
                gross_amount,
                refunded_before_settlement,
                settled_amount,
                fee_amount,
                net_amount,
            )| SettlementSummary {
                settlement_state,
                gross_amount,
                refunded_before_settlement,
                settled_amount,
                fee_amount,
                net_amount,
            },
        );

        Ok(Some(PaymentDetail {
            payment,
            attempts,
            refund_totals: RefundTotals {
                reserved,
                succeeded,
                failed,
            },
            refundable_amount,
            settlement_summary,
        }))
    }

    async fn list(
        &self,
        merchant_id: &str,
        filters: &PaymentFilters,
    ) -> Result<Vec<PaymentDetails>, CoreRepositoryError> {
        let cursor = filters.cursor.as_ref();
        sqlx::query_as!(
            PaymentDetails,
            r#"
            SELECT id, order_ref, amount, currency, capture_mode, description,
                   status, version, created_at, expires_at
            FROM payment_intents
            WHERE merchant_id = $1
              AND ($2::text IS NULL OR status = $2)
              AND ($3::text IS NULL OR order_ref = $3)
              AND ($4::timestamptz IS NULL OR created_at >= $4)
              AND ($5::timestamptz IS NULL OR created_at < $5)
              AND ($6::timestamptz IS NULL OR (created_at, id) < ($6, $7::text))
            ORDER BY created_at DESC, id DESC
            LIMIT $8
            "#,
            merchant_id,
            filters.status.map(|status| status.as_str()),
            filters.order_ref.as_deref(),
            filters.created_from,
            filters.created_before,
            cursor.map(|cursor| cursor.created_at),
            cursor.map(|cursor| cursor.id.as_str()),
            i64::from(filters.limit) + 1,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|error| map_sqlx_error(error, None))
    }

    async fn create_with_checkout(
        &self,
        actor: &PaymentCreationActor,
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

        let authorized: Option<String> = if let Some(key_id) = actor.api_key_id.as_deref() {
            sqlx::query_scalar(
                "SELECT k.id
                 FROM api_keys AS k
                 JOIN merchants AS m ON m.id = k.merchant_id
                 WHERE m.id = $1 AND k.id = $2
                   AND m.deleted_at IS NULL AND k.revoked_at IS NULL
                   AND 'payments:write' = ANY(k.scopes)
                 FOR SHARE OF m, k",
            )
            .bind(&actor.merchant_id)
            .bind(key_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|error| map_sqlx_error(error, None))?
        } else if let Some(user_id) = actor.user_id.as_deref() {
            sqlx::query_scalar(
                "SELECT mm.user_id
                 FROM merchant_memberships AS mm
                 JOIN merchants AS m ON m.id = mm.merchant_id
                 WHERE mm.merchant_id = $1 AND mm.user_id = $2
                   AND mm.role = 'owner' AND m.deleted_at IS NULL
                 FOR SHARE OF m, mm",
            )
            .bind(&actor.merchant_id)
            .bind(user_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|error| map_sqlx_error(error, None))?
        } else {
            None
        };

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
            actor.merchant_id,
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
                actor.merchant_id,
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
                description, status, version, fee_bps, expires_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
            RETURNING expires_at
            "#,
            intent.id,
            actor.merchant_id,
            request.order_ref,
            request.amount,
            request.currency.as_str(),
            request.capture_mode.as_str(),
            request.description,
            INITIAL_PAYMENT_STATUS,
            INITIAL_PAYMENT_VERSION,
            intent.fee_bps,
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

        append_outbox(
            &mut tx,
            &actor.merchant_id,
            "payment_intent",
            &intent.id,
            1,
            "payment.created",
            serde_json::json!({
                "payment_id": intent.id,
                "order_ref": request.order_ref,
                "amount": request.amount,
                "currency": request.currency.as_str(),
                "capture_mode": request.capture_mode.as_str(),
                "status": INITIAL_PAYMENT_STATUS,
            }),
        )
        .await?;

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
