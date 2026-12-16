use chrono::{DateTime, Utc};

use crate::{
    application::errors::CoreRepositoryError,
    domain::ledger::{BalanceSummary, LedgerEntryView},
};

#[async_trait::async_trait]
pub trait LedgerRepository: Send + Sync {
    async fn balances(&self, merchant_id: &str) -> Result<BalanceSummary, CoreRepositoryError>;

    async fn list_entries(
        &self,
        merchant_id: &str,
        from: Option<DateTime<Utc>>,
        before: Option<DateTime<Utc>>,
        limit: i64,
    ) -> Result<Vec<LedgerEntryView>, CoreRepositoryError>;
}
