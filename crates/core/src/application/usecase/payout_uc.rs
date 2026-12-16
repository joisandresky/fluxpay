use std::sync::Arc;

use validator::Validate;

use crate::{
    application::{errors::CoreUsecaseError, ports::payout_repo::PayoutRepository},
    domain::payout::{CreatePayout, PayoutDetails},
    utils::csv::escape_csv_cell,
};

pub struct PayoutUsecase {
    repository: Arc<dyn PayoutRepository>,
}

impl PayoutUsecase {
    pub fn new(repository: Arc<dyn PayoutRepository>) -> Self {
        Self { repository }
    }

    pub async fn create(
        &self,
        merchant_id: &str,
        idempotency_key: &str,
        request: CreatePayout,
    ) -> Result<PayoutDetails, CoreUsecaseError> {
        request.validate()?;
        Ok(self
            .repository
            .create(merchant_id, idempotency_key, &request)
            .await?)
    }

    pub async fn get(
        &self,
        merchant_id: &str,
        id: &str,
    ) -> Result<PayoutDetails, CoreUsecaseError> {
        self.repository
            .find(merchant_id, id)
            .await?
            .ok_or(CoreUsecaseError::NotFound)
    }

    pub async fn list(&self, merchant_id: &str) -> Result<Vec<PayoutDetails>, CoreUsecaseError> {
        Ok(self.repository.list(merchant_id).await?)
    }

    pub async fn export_csv(&self, merchant_id: &str) -> Result<String, CoreUsecaseError> {
        let payouts = self.repository.list(merchant_id).await?;
        let mut csv = String::from("id,amount,currency,status,created_at,updated_at\n");
        for payout in payouts {
            let cells = [
                payout.id,
                payout.amount.to_string(),
                payout.currency,
                payout.status,
                payout.created_at.to_rfc3339(),
                payout.updated_at.to_rfc3339(),
            ];
            csv.push_str(
                &cells
                    .iter()
                    .map(|cell| escape_csv_cell(cell))
                    .collect::<Vec<_>>()
                    .join(","),
            );
            csv.push('\n');
        }
        Ok(csv)
    }
}
