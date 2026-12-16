use std::sync::Arc;

use crate::{
    application::{errors::CoreUsecaseError, ports::settlement_repo::SettlementRepository},
    domain::settlement::SettlementDetails,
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
}
