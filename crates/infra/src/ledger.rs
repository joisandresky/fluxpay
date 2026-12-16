use fluxpay_core::application::errors::CoreRepositoryError;
use fluxpay_telemetry::metrics::metrics;
use sqlx::{Postgres, Transaction};
use ulid::Ulid;

use crate::repositories::map_sqlx_error;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Debit,
    Credit,
}

impl Direction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Debit => "DEBIT",
            Self::Credit => "CREDIT",
        }
    }
}

pub struct PostingLine {
    pub account_id: String,
    pub direction: Direction,
    pub amount: i64,
}

pub struct MerchantAccounts {
    pub pending: String,
    pub available: String,
    pub refund_reserved: String,
    pub payout_reserved: String,
}

pub struct PlatformAccounts {
    pub sandbox_cash: String,
    pub fee_revenue: String,
}

pub fn db_error(error: sqlx::Error) -> CoreRepositoryError {
    map_sqlx_error(error, None)
}

pub async fn ensure_account(
    tx: &mut Transaction<'_, Postgres>,
    owner_type: &str,
    owner_id: &str,
    account_type: &str,
) -> Result<String, CoreRepositoryError> {
    let id = Ulid::generate().to_string();
    sqlx::query(
        "INSERT INTO ledger_accounts (id, owner_type, owner_id, currency, account_type)
         VALUES ($1, $2, $3, 'IDR', $4)
         ON CONFLICT (owner_type, owner_id, currency, account_type) DO NOTHING",
    )
    .bind(&id)
    .bind(owner_type)
    .bind(owner_id)
    .bind(account_type)
    .execute(&mut **tx)
    .await
    .map_err(db_error)?;

    sqlx::query_scalar(
        "SELECT id FROM ledger_accounts
         WHERE owner_type = $1 AND owner_id = $2 AND currency = 'IDR' AND account_type = $3",
    )
    .bind(owner_type)
    .bind(owner_id)
    .bind(account_type)
    .fetch_one(&mut **tx)
    .await
    .map_err(db_error)
}

pub async fn ensure_merchant_accounts(
    tx: &mut Transaction<'_, Postgres>,
    merchant_id: &str,
) -> Result<MerchantAccounts, CoreRepositoryError> {
    Ok(MerchantAccounts {
        pending: ensure_account(tx, "MERCHANT", merchant_id, "MERCHANT_PENDING").await?,
        available: ensure_account(tx, "MERCHANT", merchant_id, "MERCHANT_AVAILABLE").await?,
        refund_reserved: ensure_account(tx, "MERCHANT", merchant_id, "MERCHANT_REFUND_RESERVED")
            .await?,
        payout_reserved: ensure_account(tx, "MERCHANT", merchant_id, "MERCHANT_PAYOUT_RESERVED")
            .await?,
    })
}

pub async fn ensure_platform_accounts(
    tx: &mut Transaction<'_, Postgres>,
) -> Result<PlatformAccounts, CoreRepositoryError> {
    Ok(PlatformAccounts {
        sandbox_cash: ensure_account(tx, "PLATFORM", "platform", "SANDBOX_CASH").await?,
        fee_revenue: ensure_account(tx, "PLATFORM", "platform", "FEE_REVENUE").await?,
    })
}

pub async fn clearing_account(
    tx: &mut Transaction<'_, Postgres>,
    provider_id: &str,
) -> Result<String, CoreRepositoryError> {
    ensure_account(tx, "PROVIDER", provider_id, "PSP_CLEARING").await
}

/// Post a balanced immutable journal and update balance projections atomically.
/// Returns false when the same source posting already exists (idempotent).
pub async fn post_journal(
    tx: &mut Transaction<'_, Postgres>,
    source_type: &str,
    source_id: &str,
    posting_kind: &str,
    currency: &str,
    lines: &[PostingLine],
) -> Result<bool, CoreRepositoryError> {
    let result =
        post_journal_inner(tx, source_type, source_id, posting_kind, currency, lines).await;
    if result.is_err() {
        metrics()
            .journal_failures
            .with_label_values(&[posting_kind])
            .inc();
    }
    result
}

async fn post_journal_inner(
    tx: &mut Transaction<'_, Postgres>,
    source_type: &str,
    source_id: &str,
    posting_kind: &str,
    currency: &str,
    lines: &[PostingLine],
) -> Result<bool, CoreRepositoryError> {
    if lines.is_empty() {
        return Err(CoreRepositoryError::Unexpected);
    }

    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (
            SELECT 1 FROM journals
            WHERE source_type = $1 AND source_id = $2 AND posting_kind = $3
        )",
    )
    .bind(source_type)
    .bind(source_id)
    .bind(posting_kind)
    .fetch_one(&mut **tx)
    .await
    .map_err(db_error)?;
    if exists {
        return Ok(false);
    }

    let mut debit_total: i128 = 0;
    let mut credit_total: i128 = 0;
    for line in lines {
        if line.amount <= 0 {
            return Err(CoreRepositoryError::Unexpected);
        }
        match line.direction {
            Direction::Debit => debit_total += i128::from(line.amount),
            Direction::Credit => credit_total += i128::from(line.amount),
        }
    }
    if debit_total != credit_total {
        return Err(CoreRepositoryError::Unexpected);
    }

    let mut account_ids: Vec<String> = lines.iter().map(|line| line.account_id.clone()).collect();
    account_ids.sort();
    account_ids.dedup();

    sqlx::query(
        "INSERT INTO balance_projection (account_id)
         SELECT id FROM ledger_accounts WHERE id = ANY($1)
         ON CONFLICT (account_id) DO NOTHING",
    )
    .bind(&account_ids)
    .execute(&mut **tx)
    .await
    .map_err(db_error)?;

    let locked: Vec<(String, i64, String, String)> = sqlx::query_as(
        "SELECT bp.account_id, bp.balance, a.account_type, a.currency
         FROM balance_projection bp
         JOIN ledger_accounts a ON a.id = bp.account_id
         WHERE bp.account_id = ANY($1)
         ORDER BY bp.account_id
         FOR UPDATE OF bp",
    )
    .bind(&account_ids)
    .fetch_all(&mut **tx)
    .await
    .map_err(db_error)?;

    if locked.len() != account_ids.len() {
        return Err(CoreRepositoryError::Unexpected);
    }
    if locked
        .iter()
        .any(|(_, _, _, account_currency)| account_currency != currency)
    {
        return Err(CoreRepositoryError::Unexpected);
    }

    let journal_id = Ulid::generate().to_string();
    sqlx::query(
        "INSERT INTO journals (id, source_type, source_id, posting_kind, currency)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(&journal_id)
    .bind(source_type)
    .bind(source_id)
    .bind(posting_kind)
    .bind(currency)
    .execute(&mut **tx)
    .await
    .map_err(db_error)?;

    let mut deltas: std::collections::HashMap<String, i128> = locked
        .iter()
        .map(|(account_id, balance, _, _)| (account_id.clone(), i128::from(*balance)))
        .collect();

    for line in lines {
        let (_, _, account_type, _) = locked
            .iter()
            .find(|(account_id, _, _, _)| account_id == &line.account_id)
            .ok_or(CoreRepositoryError::Unexpected)?;
        let debit_normal = matches!(account_type.as_str(), "PSP_CLEARING" | "SANDBOX_CASH");
        let delta = match (debit_normal, line.direction) {
            (true, Direction::Debit) | (false, Direction::Credit) => i128::from(line.amount),
            _ => -i128::from(line.amount),
        };
        *deltas.entry(line.account_id.clone()).or_default() += delta;

        sqlx::query(
            "INSERT INTO ledger_entries (id, journal_id, account_id, direction, amount)
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(Ulid::generate().to_string())
        .bind(&journal_id)
        .bind(&line.account_id)
        .bind(line.direction.as_str())
        .bind(line.amount)
        .execute(&mut **tx)
        .await
        .map_err(db_error)?;
    }

    for (account_id, new_balance) in deltas {
        if new_balance < 0 || new_balance > i128::from(i64::MAX) {
            return Err(CoreRepositoryError::InsufficientBalance);
        }
        sqlx::query(
            "UPDATE balance_projection
             SET balance = $2, version = version + 1, updated_at = now()
             WHERE account_id = $1",
        )
        .bind(&account_id)
        .bind(new_balance as i64)
        .execute(&mut **tx)
        .await
        .map_err(db_error)?;
    }

    Ok(true)
}

pub async fn available_balance(
    tx: &mut Transaction<'_, Postgres>,
    merchant_id: &str,
) -> Result<i64, CoreRepositoryError> {
    let accounts = ensure_merchant_accounts(tx, merchant_id).await?;
    let balance: i64 = sqlx::query_scalar(
        "SELECT COALESCE((SELECT balance FROM balance_projection WHERE account_id = $1), 0)",
    )
    .bind(&accounts.available)
    .fetch_one(&mut **tx)
    .await
    .map_err(db_error)?;
    Ok(balance)
}
