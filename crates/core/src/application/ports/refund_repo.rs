use crate::{
    application::errors::CoreRepositoryError,
    domain::refund::{CreateRefund, RefundDetails},
};

#[async_trait::async_trait]
pub trait RefundRepository: Send + Sync {
    async fn create(
        &self,
        merchant_id: &str,
        idempotency_key: &str,
        payment_id: &str,
        request: &CreateRefund,
    ) -> Result<RefundDetails, CoreRepositoryError>;

    async fn find(
        &self,
        merchant_id: &str,
        id: &str,
    ) -> Result<Option<RefundDetails>, CoreRepositoryError>;

    async fn list(
        &self,
        merchant_id: &str,
        payment_id: Option<&str>,
    ) -> Result<Vec<RefundDetails>, CoreRepositoryError>;
}
