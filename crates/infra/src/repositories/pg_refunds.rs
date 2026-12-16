use fluxpay_core::{
    application::{errors::CoreRepositoryError, ports::refund_repo::RefundRepository},
    domain::refund::{CreateRefund, RefundDetails},
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use ulid::Ulid;

use crate::{
    events::append_outbox,
    idempotency::{IdempotencyClaim, claim_or_replay, store_response},
    ledger::{Direction, db_error, ensure_merchant_accounts, post_journal},
    repositories::pg_provider_jobs::{OperationOwner, OperationRequest, PgProviderJobs},
};

pub struct PgRefundRepository {
    pool: PgPool,
}

impl PgRefundRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[derive(Serialize)]
struct RefundFingerprint<'a> {
    payment_id: &'a str,
    amount: i64,
    reason: &'a Option<String>,
}

#[derive(sqlx::FromRow)]
struct RefundRow {
    id: String,
    payment_intent_id: String,
    merchant_id: String,
    amount: i64,
    currency: String,
    reason: Option<String>,
    status: String,
    funding_bucket: String,
    created_at: chrono::DateTime<chrono::Utc>,
    updated_at: chrono::DateTime<chrono::Utc>,
}

impl From<RefundRow> for RefundDetails {
    fn from(row: RefundRow) -> Self {
        Self {
            id: row.id,
            payment_id: row.payment_intent_id,
            merchant_id: row.merchant_id,
            amount: row.amount,
            currency: row.currency,
            reason: row.reason,
            status: row.status,
            funding_bucket: row.funding_bucket,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

#[async_trait::async_trait]
impl RefundRepository for PgRefundRepository {
    async fn create(
        &self,
        merchant_id: &str,
        idempotency_key: &str,
        payment_id: &str,
        request: &CreateRefund,
    ) -> Result<RefundDetails, CoreRepositoryError> {
        let canonical = serde_json::to_vec(&RefundFingerprint {
            payment_id,
            amount: request.amount,
            reason: &request.reason,
        })
        .map_err(|_| CoreRepositoryError::Unexpected)?;
        let fingerprint: [u8; 32] = Sha256::digest(&canonical).into();

        let mut tx = self.pool.begin().await.map_err(db_error)?;
        let claim = claim_or_replay::<RefundDetails>(
            &mut tx,
            merchant_id,
            "refunds:create",
            idempotency_key,
            &fingerprint,
        )
        .await?;
        let record_id = match claim {
            IdempotencyClaim::Replay(response) => {
                tx.commit().await.map_err(db_error)?;
                return Ok(response);
            }
            IdempotencyClaim::Claimed(id) => id,
        };

        let intent: Option<(String, String)> = sqlx::query_as(
            "SELECT status, currency FROM payment_intents
             WHERE merchant_id = $1 AND id = $2 FOR UPDATE",
        )
        .bind(merchant_id)
        .bind(payment_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_error)?;
        let (status, currency) = intent.ok_or(CoreRepositoryError::NotFound)?;
        if status != "SUCCEEDED" {
            return Err(CoreRepositoryError::PaymentNotCaptured);
        }

        let allocation: Option<(String, i64, String, String, String)> = sqlx::query_as(
            "SELECT id, gross_amount, settlement_state, attempt_id, provider_id
             FROM capture_allocations WHERE payment_intent_id = $1 FOR UPDATE",
        )
        .bind(payment_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_error)?;
        let (allocation_id, gross_amount, settlement_state, attempt_id, allocation_provider_id) =
            allocation.ok_or(CoreRepositoryError::PaymentNotCaptured)?;

        let (used_refunds,): (i64,) = sqlx::query_as(
            "SELECT COALESCE(SUM(amount), 0)::bigint FROM refunds
             WHERE capture_allocation_id = $1 AND status IN ('REQUESTED', 'PROCESSING', 'SUCCEEDED')",
        )
        .bind(&allocation_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_error)?;
        if i128::from(used_refunds) + i128::from(request.amount) > i128::from(gross_amount) {
            return Err(CoreRepositoryError::RefundExceedsCapture);
        }

        let funding_bucket = match settlement_state.as_str() {
            "PENDING" => "PRE_SETTLEMENT",
            "SETTLED" => "POST_SETTLEMENT",
            _ => return Err(CoreRepositoryError::StateConflict),
        };

        let captured: Option<(String, String, i64, String, String)> = sqlx::query_as(
            "SELECT provider_origin, routing_reason, routing_version,
                    COALESCE(provider_ref, ''), COALESCE(request->>'method', 'CARD_TEST')
             FROM provider_operations
             WHERE attempt_id = $1 AND provider_id = $2
               AND status = 'SUCCEEDED'
               AND request->>'type' IN ('CHARGE', 'CAPTURE')
             ORDER BY CASE WHEN request->>'type' = 'CAPTURE' THEN 0 ELSE 1 END, id DESC
             LIMIT 1",
        )
        .bind(&attempt_id)
        .bind(&allocation_provider_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_error)?;
        let Some((provider_origin, routing_reason, routing_version, provider_ref, method)) =
            captured
        else {
            return Err(CoreRepositoryError::Unexpected);
        };
        let provider_id = allocation_provider_id;
        if provider_ref.is_empty() {
            return Err(CoreRepositoryError::Unexpected);
        }

        let refund_id = Ulid::generate().to_string();
        sqlx::query(
            "INSERT INTO refunds
             (id, payment_intent_id, merchant_id, amount, currency, reason, status,
              funding_bucket, capture_allocation_id, idempotency_key, request_fingerprint)
             VALUES ($1, $2, $3, $4, $5, $6, 'REQUESTED', $7, $8, $9, $10)",
        )
        .bind(&refund_id)
        .bind(payment_id)
        .bind(merchant_id)
        .bind(request.amount)
        .bind(&currency)
        .bind(&request.reason)
        .bind(funding_bucket)
        .bind(&allocation_id)
        .bind(idempotency_key)
        .bind(&fingerprint[..])
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;

        let accounts = ensure_merchant_accounts(&mut tx, merchant_id).await?;
        match funding_bucket {
            "PRE_SETTLEMENT" => {
                sqlx::query(
                    "UPDATE capture_allocations SET pending_reserved = pending_reserved + $2 WHERE id = $1",
                )
                .bind(&allocation_id)
                .bind(request.amount)
                .execute(&mut *tx)
                .await
                .map_err(db_error)?;
                post_journal(
                    &mut tx,
                    "REFUND",
                    &refund_id,
                    "RESERVE",
                    &currency,
                    &[
                        ledger_debit(accounts.pending.clone(), request.amount),
                        ledger_credit(accounts.refund_reserved.clone(), request.amount),
                    ],
                )
                .await?;
            }
            _ => {
                post_journal(
                    &mut tx,
                    "REFUND",
                    &refund_id,
                    "RESERVE",
                    &currency,
                    &[
                        ledger_debit(accounts.available.clone(), request.amount),
                        ledger_credit(accounts.refund_reserved.clone(), request.amount),
                    ],
                )
                .await?;
            }
        }

        let operation_id = Ulid::generate().to_string();
        let operation = OperationRequest {
            operation_id: operation_id.clone(),
            kind: "REFUND".into(),
            merchant_ref: merchant_id.into(),
            amount: request.amount,
            currency: currency.clone(),
            method,
            authorization_ref: None,
            related_ref: Some(provider_ref),
        };
        PgProviderJobs::insert_operation_and_job(
            &mut tx,
            OperationOwner::Refund(refund_id.clone()),
            &provider_id,
            &provider_origin,
            routing_version,
            &routing_reason,
            &operation,
        )
        .await?;
        sqlx::query("UPDATE refunds SET provider_operation_id = $2 WHERE id = $1")
            .bind(&refund_id)
            .bind(&operation_id)
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;

        append_outbox(
            &mut tx,
            merchant_id,
            "refund",
            &refund_id,
            1,
            "refund.requested",
            serde_json::json!({
                "refund_id": refund_id,
                "payment_id": payment_id,
                "amount": request.amount,
                "currency": currency,
                "status": "REQUESTED",
            }),
        )
        .await?;

        let details: RefundRow = sqlx::query_as(
            "SELECT id, payment_intent_id, merchant_id, amount, currency, reason, status,
                    funding_bucket, created_at, updated_at
             FROM refunds WHERE id = $1",
        )
        .bind(&refund_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_error)?;
        let details: RefundDetails = details.into();
        store_response(&mut tx, &record_id, 202, &details).await?;
        tx.commit().await.map_err(db_error)?;
        Ok(details)
    }

    async fn find(
        &self,
        merchant_id: &str,
        id: &str,
    ) -> Result<Option<RefundDetails>, CoreRepositoryError> {
        sqlx::query_as::<_, RefundRow>(
            "SELECT id, payment_intent_id, merchant_id, amount, currency, reason, status,
                    funding_bucket, created_at, updated_at
             FROM refunds WHERE merchant_id = $1 AND id = $2",
        )
        .bind(merchant_id)
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map(|row| row.map(RefundDetails::from))
        .map_err(db_error)
    }

    async fn list(
        &self,
        merchant_id: &str,
        payment_id: Option<&str>,
    ) -> Result<Vec<RefundDetails>, CoreRepositoryError> {
        sqlx::query_as::<_, RefundRow>(
            "SELECT id, payment_intent_id, merchant_id, amount, currency, reason, status,
                    funding_bucket, created_at, updated_at
             FROM refunds
             WHERE merchant_id = $1 AND ($2::text IS NULL OR payment_intent_id = $2)
             ORDER BY created_at DESC, id DESC",
        )
        .bind(merchant_id)
        .bind(payment_id)
        .fetch_all(&self.pool)
        .await
        .map(|rows| rows.into_iter().map(RefundDetails::from).collect())
        .map_err(db_error)
    }
}

fn ledger_debit(account_id: String, amount: i64) -> crate::ledger::PostingLine {
    crate::ledger::PostingLine {
        account_id,
        direction: Direction::Debit,
        amount,
    }
}

fn ledger_credit(account_id: String, amount: i64) -> crate::ledger::PostingLine {
    crate::ledger::PostingLine {
        account_id,
        direction: Direction::Credit,
        amount,
    }
}
