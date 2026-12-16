use fluxpay_core::{
    application::{errors::CoreRepositoryError, ports::settlement_repo::SettlementRepository},
    domain::settlement::{SettlementDetails, SettlementItemDetails},
};
use sqlx::PgPool;

use crate::ledger::db_error;

pub struct PgSettlementRepository {
    pool: PgPool,
}

impl PgSettlementRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[derive(sqlx::FromRow)]
struct SettlementRow {
    id: String,
    merchant_id: String,
    provider_id: String,
    currency: String,
    eligible_amount: i64,
    fee_bps: i32,
    fee_amount: i64,
    net_amount: i64,
    status: String,
    created_at: chrono::DateTime<chrono::Utc>,
    updated_at: chrono::DateTime<chrono::Utc>,
}

#[derive(sqlx::FromRow)]
struct SettlementItemRow {
    capture_id: String,
    gross_amount: i64,
    refunded_before_settlement: i64,
    eligible_amount: i64,
    fee_amount: i64,
    net_amount: i64,
}

impl From<SettlementItemRow> for SettlementItemDetails {
    fn from(row: SettlementItemRow) -> Self {
        Self {
            capture_id: row.capture_id,
            gross_amount: row.gross_amount,
            refunded_before_settlement: row.refunded_before_settlement,
            eligible_amount: row.eligible_amount,
            fee_amount: row.fee_amount,
            net_amount: row.net_amount,
        }
    }
}

#[async_trait::async_trait]
impl SettlementRepository for PgSettlementRepository {
    async fn find(
        &self,
        merchant_id: &str,
        id: &str,
    ) -> Result<Option<SettlementDetails>, CoreRepositoryError> {
        let row: Option<SettlementRow> = sqlx::query_as(
            "SELECT id, merchant_id, provider_id, currency, eligible_amount, fee_bps,
                    fee_amount, net_amount, status, created_at, updated_at
             FROM settlements WHERE merchant_id = $1 AND id = $2",
        )
        .bind(merchant_id)
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(db_error)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let items: Vec<SettlementItemRow> = sqlx::query_as(
            "SELECT capture_id, gross_amount, refunded_before_settlement, eligible_amount,
                    fee_amount, net_amount
             FROM settlement_items WHERE settlement_id = $1 AND NOT released
             ORDER BY capture_id",
        )
        .bind(&row.id)
        .fetch_all(&self.pool)
        .await
        .map_err(db_error)?;
        Ok(Some(SettlementDetails {
            id: row.id,
            merchant_id: row.merchant_id,
            provider_id: row.provider_id,
            currency: row.currency,
            eligible_amount: row.eligible_amount,
            fee_bps: row.fee_bps,
            fee_amount: row.fee_amount,
            net_amount: row.net_amount,
            status: row.status,
            created_at: row.created_at,
            updated_at: row.updated_at,
            items: items.into_iter().map(SettlementItemDetails::from).collect(),
        }))
    }

    async fn list(&self, merchant_id: &str) -> Result<Vec<SettlementDetails>, CoreRepositoryError> {
        let rows: Vec<SettlementRow> = sqlx::query_as(
            "SELECT id, merchant_id, provider_id, currency, eligible_amount, fee_bps,
                    fee_amount, net_amount, status, created_at, updated_at
             FROM settlements WHERE merchant_id = $1
             ORDER BY created_at DESC, id DESC",
        )
        .bind(merchant_id)
        .fetch_all(&self.pool)
        .await
        .map_err(db_error)?;
        let mut result = Vec::with_capacity(rows.len());
        for row in rows {
            let items: Vec<SettlementItemRow> = sqlx::query_as(
                "SELECT capture_id, gross_amount, refunded_before_settlement, eligible_amount,
                        fee_amount, net_amount
                 FROM settlement_items WHERE settlement_id = $1 AND NOT released
                 ORDER BY capture_id",
            )
            .bind(&row.id)
            .fetch_all(&self.pool)
            .await
            .map_err(db_error)?;
            result.push(SettlementDetails {
                id: row.id,
                merchant_id: row.merchant_id,
                provider_id: row.provider_id,
                currency: row.currency,
                eligible_amount: row.eligible_amount,
                fee_bps: row.fee_bps,
                fee_amount: row.fee_amount,
                net_amount: row.net_amount,
                status: row.status,
                created_at: row.created_at,
                updated_at: row.updated_at,
                items: items.into_iter().map(SettlementItemDetails::from).collect(),
            });
        }
        Ok(result)
    }
}
