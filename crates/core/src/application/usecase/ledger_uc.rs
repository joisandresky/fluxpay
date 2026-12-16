use std::sync::Arc;

use chrono::{DateTime, Utc};

use crate::{
    application::{errors::CoreUsecaseError, ports::ledger_repo::LedgerRepository},
    domain::ledger::{BalanceSummary, LedgerEntryView},
    utils::csv::escape_csv_cell,
};

pub struct LedgerUsecase {
    repository: Arc<dyn LedgerRepository>,
}

impl LedgerUsecase {
    pub fn new(repository: Arc<dyn LedgerRepository>) -> Self {
        Self { repository }
    }

    pub async fn balances(&self, merchant_id: &str) -> Result<BalanceSummary, CoreUsecaseError> {
        Ok(self.repository.balances(merchant_id).await?)
    }

    pub async fn entries(
        &self,
        merchant_id: &str,
        from: Option<DateTime<Utc>>,
        before: Option<DateTime<Utc>>,
        limit: i64,
    ) -> Result<Vec<LedgerEntryView>, CoreUsecaseError> {
        Ok(self
            .repository
            .list_entries(merchant_id, from, before, limit)
            .await?)
    }

    pub async fn export_csv(
        &self,
        merchant_id: &str,
        from: Option<DateTime<Utc>>,
        before: Option<DateTime<Utc>>,
    ) -> Result<String, CoreUsecaseError> {
        let entries = self
            .repository
            .list_entries(merchant_id, from, before, 10_000)
            .await?;
        let mut csv = String::from(
            "entry_id,journal_id,source_type,source_id,posting_kind,account_type,direction,amount,currency,created_at\n",
        );
        for entry in entries {
            let cells = [
                entry.id,
                entry.journal_id,
                entry.source_type,
                entry.source_id,
                entry.posting_kind,
                entry.account_type,
                entry.direction,
                entry.amount.to_string(),
                entry.currency,
                entry.created_at.to_rfc3339(),
            ];
            let row = cells
                .iter()
                .map(|cell| escape_csv_cell(cell))
                .collect::<Vec<_>>()
                .join(",");
            csv.push_str(&row);
            csv.push('\n');
        }
        Ok(csv)
    }
}
