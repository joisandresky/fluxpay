use crate::{
    application::errors::CoreRepositoryError,
    domain::payout::{CreatePayout, PayoutDetails},
};

#[async_trait::async_trait]
pub trait PayoutRepository: Send + Sync {
    async fn create(
        &self,
        merchant_id: &str,
        idempotency_key: &str,
        request: &CreatePayout,
    ) -> Result<PayoutDetails, CoreRepositoryError>;

    async fn find(
        &self,
        merchant_id: &str,
        id: &str,
    ) -> Result<Option<PayoutDetails>, CoreRepositoryError>;

    async fn list(&self, merchant_id: &str) -> Result<Vec<PayoutDetails>, CoreRepositoryError>;
}
