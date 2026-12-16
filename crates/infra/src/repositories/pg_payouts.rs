use std::sync::Arc;

use fluxpay_core::{
    application::{errors::CoreRepositoryError, ports::payout_repo::PayoutRepository},
    domain::payout::{CreatePayout, PayoutDetails},
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use ulid::Ulid;

use crate::{
    events::append_outbox,
    idempotency::{IdempotencyClaim, claim_or_replay, store_response},
    ledger::{Direction, PostingLine, db_error, ensure_merchant_accounts, post_journal},
    merchant_routing::load_overrides,
    provider_routing::ProviderRouting,
    repositories::pg_provider_jobs::{OperationOwner, OperationRequest, PgProviderJobs},
};

pub struct PgPayoutRepository {
    pool: PgPool,
    routing: Arc<ProviderRouting>,
}

impl PgPayoutRepository {
    pub fn new(pool: PgPool, routing: Arc<ProviderRouting>) -> Self {
        Self { pool, routing }
    }
}

#[derive(Serialize)]
struct PayoutFingerprint {
    amount: i64,
}

#[derive(sqlx::FromRow)]
struct PayoutRow {
    id: String,
    merchant_id: String,
    amount: i64,
    currency: String,
    status: String,
    created_at: chrono::DateTime<chrono::Utc>,
    updated_at: chrono::DateTime<chrono::Utc>,
}

impl From<PayoutRow> for PayoutDetails {
    fn from(row: PayoutRow) -> Self {
        Self {
            id: row.id,
            merchant_id: row.merchant_id,
            amount: row.amount,
            currency: row.currency,
            status: row.status,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

#[async_trait::async_trait]
impl PayoutRepository for PgPayoutRepository {
    async fn create(
        &self,
        merchant_id: &str,
        idempotency_key: &str,
        request: &CreatePayout,
    ) -> Result<PayoutDetails, CoreRepositoryError> {
        let canonical = serde_json::to_vec(&PayoutFingerprint {
            amount: request.amount,
        })
        .map_err(|_| CoreRepositoryError::Unexpected)?;
        let fingerprint: [u8; 32] = Sha256::digest(&canonical).into();

        let mut tx = self.pool.begin().await.map_err(db_error)?;
        let claim = claim_or_replay::<PayoutDetails>(
            &mut tx,
            merchant_id,
            "payouts:create",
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

        let merchant_exists: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM merchants WHERE id = $1 AND deleted_at IS NULL)",
        )
        .bind(merchant_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_error)?;
        if !merchant_exists {
            return Err(CoreRepositoryError::NotFound);
        }

        let (custom_version, overrides) = load_overrides(&mut *tx, merchant_id).await?;
        let route = self
            .routing
            .default_provider_with_overrides(&overrides, custom_version)
            .ok_or(CoreRepositoryError::Conflict)?;
        let payout_id = Ulid::generate().to_string();
        sqlx::query(
            "INSERT INTO payouts
             (id, merchant_id, amount, currency, status, idempotency_key, request_fingerprint)
             VALUES ($1, $2, $3, 'IDR', 'REQUESTED', $4, $5)",
        )
        .bind(&payout_id)
        .bind(merchant_id)
        .bind(request.amount)
        .bind(idempotency_key)
        .bind(&fingerprint[..])
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;

        let accounts = ensure_merchant_accounts(&mut tx, merchant_id).await?;
        post_journal(
            &mut tx,
            "PAYOUT",
            &payout_id,
            "RESERVE",
            "IDR",
            &[
                PostingLine {
                    account_id: accounts.available.clone(),
                    direction: Direction::Debit,
                    amount: request.amount,
                },
                PostingLine {
                    account_id: accounts.payout_reserved.clone(),
                    direction: Direction::Credit,
                    amount: request.amount,
                },
            ],
        )
        .await?;

        let operation_id = Ulid::generate().to_string();
        let operation = OperationRequest {
            operation_id: operation_id.clone(),
            kind: "PAYOUT".into(),
            merchant_ref: merchant_id.into(),
            amount: request.amount,
            currency: "IDR".into(),
            method: "CARD_TEST".into(),
            authorization_ref: None,
            related_ref: None,
        };
        PgProviderJobs::insert_operation_and_job(
            &mut tx,
            OperationOwner::Payout(payout_id.clone()),
            &route.provider.id,
            &route.provider.base_url,
            i64::from(route.config_version),
            route.reason,
            &operation,
        )
        .await?;
        sqlx::query("UPDATE payouts SET provider_operation_id = $2 WHERE id = $1")
            .bind(&payout_id)
            .bind(&operation_id)
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;

        append_outbox(
            &mut tx,
            merchant_id,
            "payout",
            &payout_id,
            1,
            "payout.requested",
            serde_json::json!({
                "payout_id": payout_id,
                "merchant_id": merchant_id,
                "amount": request.amount,
                "currency": "IDR",
                "status": "REQUESTED",
            }),
        )
        .await?;

        let row: PayoutRow = sqlx::query_as(
            "SELECT id, merchant_id, amount, currency, status, created_at, updated_at
             FROM payouts WHERE id = $1",
        )
        .bind(&payout_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_error)?;
        let details: PayoutDetails = row.into();
        store_response(&mut tx, &record_id, 202, &details).await?;
        tx.commit().await.map_err(db_error)?;
        Ok(details)
    }

    async fn find(
        &self,
        merchant_id: &str,
        id: &str,
    ) -> Result<Option<PayoutDetails>, CoreRepositoryError> {
        sqlx::query_as::<_, PayoutRow>(
            "SELECT id, merchant_id, amount, currency, status, created_at, updated_at
             FROM payouts WHERE merchant_id = $1 AND id = $2",
        )
        .bind(merchant_id)
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map(|row| row.map(PayoutDetails::from))
        .map_err(db_error)
    }

    async fn list(&self, merchant_id: &str) -> Result<Vec<PayoutDetails>, CoreRepositoryError> {
        sqlx::query_as::<_, PayoutRow>(
            "SELECT id, merchant_id, amount, currency, status, created_at, updated_at
             FROM payouts WHERE merchant_id = $1 ORDER BY created_at DESC, id DESC",
        )
        .bind(merchant_id)
        .fetch_all(&self.pool)
        .await
        .map(|rows| rows.into_iter().map(PayoutDetails::from).collect())
        .map_err(db_error)
    }
}
