use std::sync::Arc;

use crate::{
    application::{errors::CoreUsecaseError, ports::settlement_repo::SettlementRepository},
    domain::settlement::SettlementDetails,
    utils::csv::escape_csv_cell,
};

pub struct SettlementUsecase {
    repository: Arc<dyn SettlementRepository>,
}

impl SettlementUsecase {
    pub fn new(repository: Arc<dyn SettlementRepository>) -> Self {
        Self { repository }
    }

    pub async fn get(
        &self,
        merchant_id: &str,
        id: &str,
    ) -> Result<SettlementDetails, CoreUsecaseError> {
        self.repository
            .find(merchant_id, id)
            .await?
            .ok_or(CoreUsecaseError::NotFound)
    }

    pub async fn list(
        &self,
        merchant_id: &str,
    ) -> Result<Vec<SettlementDetails>, CoreUsecaseError> {
        Ok(self.repository.list(merchant_id).await?)
    }

    pub async fn export_csv(&self, merchant_id: &str) -> Result<String, CoreUsecaseError> {
        let settlements = self.repository.list(merchant_id).await?;
        let mut csv = String::from(
            "id,provider_id,currency,eligible_amount,fee_bps,fee_amount,net_amount,status,created_at,updated_at\n",
        );
        for settlement in settlements {
            let cells = [
                settlement.id,
                settlement.provider_id,
                settlement.currency,
                settlement.eligible_amount.to_string(),
                settlement.fee_bps.to_string(),
                settlement.fee_amount.to_string(),
                settlement.net_amount.to_string(),
                settlement.status,
                settlement.created_at.to_rfc3339(),
                settlement.updated_at.to_rfc3339(),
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
