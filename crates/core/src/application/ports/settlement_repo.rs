use crate::{application::errors::CoreRepositoryError, domain::settlement::SettlementDetails};

#[async_trait::async_trait]
pub trait SettlementRepository: Send + Sync {
    async fn find(
        &self,
        merchant_id: &str,
        id: &str,
    ) -> Result<Option<SettlementDetails>, CoreRepositoryError>;

    async fn list(&self, merchant_id: &str) -> Result<Vec<SettlementDetails>, CoreRepositoryError>;
}
