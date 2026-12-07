use crate::{
    application::errors::CoreRepositoryError,
    domain::{
        api_key::ApiKey,
        payment::{NewPaymentIntent, PaymentCreated},
    },
};

#[async_trait::async_trait]
pub trait PaymentRepository: Send + Sync {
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
