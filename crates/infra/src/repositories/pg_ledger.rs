use chrono::{DateTime, Utc};
use fluxpay_core::{
    application::{errors::CoreRepositoryError, ports::ledger_repo::LedgerRepository},
    domain::ledger::{BalanceSummary, LedgerEntryView},
};
use sqlx::PgPool;

use crate::ledger::db_error;

pub struct PgLedgerRepository {
    pool: PgPool,
}

impl PgLedgerRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait::async_trait]
impl LedgerRepository for PgLedgerRepository {
    async fn balances(&self, merchant_id: &str) -> Result<BalanceSummary, CoreRepositoryError> {
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT a.account_type, COALESCE(bp.balance, 0)::bigint
             FROM ledger_accounts a
             LEFT JOIN balance_projection bp ON bp.account_id = a.id
             WHERE a.owner_type = 'MERCHANT' AND a.owner_id = $1 AND a.currency = 'IDR'",
        )
        .bind(merchant_id)
        .fetch_all(&self.pool)
        .await
        .map_err(db_error)?;

        let mut pending = 0;
        let mut available = 0;
        let mut refund_reserved = 0;
        let mut payout_reserved = 0;
        for (account_type, balance) in rows {
            match account_type.as_str() {
                "MERCHANT_PENDING" => pending = balance,
                "MERCHANT_AVAILABLE" => available = balance,
                "MERCHANT_REFUND_RESERVED" => refund_reserved = balance,
                "MERCHANT_PAYOUT_RESERVED" => payout_reserved = balance,
                _ => {}
            }
        }

        Ok(BalanceSummary {
            merchant_id: merchant_id.to_owned(),
            currency: "IDR".into(),
            pending,
            available,
            refund_reserved,
            payout_reserved,
            as_of: Utc::now(),
        })
    }

    async fn list_entries(
        &self,
        merchant_id: &str,
        from: Option<DateTime<Utc>>,
        before: Option<DateTime<Utc>>,
        limit: i64,
    ) -> Result<Vec<LedgerEntryView>, CoreRepositoryError> {
        sqlx::query_as::<
            _,
            (
                String,
                String,
                String,
                String,
                String,
                String,
                String,
                i64,
                String,
                DateTime<Utc>,
            ),
        >(
            "SELECT e.id, e.journal_id, j.source_type, j.source_id, j.posting_kind,
                    a.account_type, e.direction, e.amount, j.currency, e.created_at
             FROM ledger_entries e
             JOIN journals j ON j.id = e.journal_id
             JOIN ledger_accounts a ON a.id = e.account_id
             WHERE a.owner_type = 'MERCHANT' AND a.owner_id = $1
               AND ($2::timestamptz IS NULL OR e.created_at >= $2)
               AND ($3::timestamptz IS NULL OR e.created_at < $3)
             ORDER BY e.created_at DESC, e.id DESC
             LIMIT $4",
        )
        .bind(merchant_id)
        .bind(from)
        .bind(before)
        .bind(limit.clamp(1, 10_000))
        .fetch_all(&self.pool)
        .await
        .map(|rows| {
            rows.into_iter()
                .map(
                    |(
                        id,
                        journal_id,
                        source_type,
                        source_id,
                        posting_kind,
                        account_type,
                        direction,
                        amount,
                        currency,
                        created_at,
                    )| LedgerEntryView {
                        id,
                        journal_id,
                        source_type,
                        source_id,
                        posting_kind,
                        account_type,
                        direction,
                        amount,
                        currency,
                        created_at,
                    },
                )
                .collect()
        })
        .map_err(db_error)
    }
}
