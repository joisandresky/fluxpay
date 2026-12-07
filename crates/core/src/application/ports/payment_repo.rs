use crate::{
    application::errors::CoreRepositoryError,
    domain::{
        api_key::ApiKey,
        payment::{NewPaymentIntent, PaymentCreated, PaymentDetails, PaymentFilters},
    },
};

#[async_trait::async_trait]
pub trait PaymentRepository: Send + Sync {
    async fn find(
        &self,
        merchant_id: &str,
        id: &str,
    ) -> Result<Option<PaymentDetails>, CoreRepositoryError>;

    async fn list(
        &self,
        merchant_id: &str,
        filters: &PaymentFilters,
    ) -> Result<Vec<PaymentDetails>, CoreRepositoryError>;

    async fn create_with_checkout(
        &self,
        key: &ApiKey,
        idempotency_key: &str,
        intent: &NewPaymentIntent,
        checkout_id: &str,
        token_hash: &str,
        checkout_url: String,
    ) -> Result<Option<PaymentCreated>, CoreRepositoryError>;
}
