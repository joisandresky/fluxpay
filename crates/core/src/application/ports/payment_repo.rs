use crate::{
    application::errors::CoreRepositoryError,
    domain::{
        api_key::ApiKey,
        payment::{
            NewPaymentIntent, PaymentAttemptStatus, PaymentClosure, PaymentCreated, PaymentDetail,
            PaymentDetails, PaymentFilters,
        },
    },
};

#[async_trait::async_trait]
pub trait PaymentRepository: Send + Sync {
    async fn start_attempt(
        &self,
        merchant_id: &str,
        intent_id: &str,
    ) -> Result<Option<String>, CoreRepositoryError>;

    async fn record_attempt_status(
        &self,
        merchant_id: &str,
        intent_id: &str,
        attempt_id: &str,
        status: PaymentAttemptStatus,
    ) -> Result<Option<()>, CoreRepositoryError>;

    async fn request_closure(
        &self,
        merchant_id: &str,
        intent_id: &str,
        closure: PaymentClosure,
    ) -> Result<Option<()>, CoreRepositoryError>;

    async fn find(
        &self,
        merchant_id: &str,
        id: &str,
    ) -> Result<Option<PaymentDetails>, CoreRepositoryError>;

    async fn find_detail(
        &self,
        merchant_id: &str,
        id: &str,
    ) -> Result<Option<PaymentDetail>, CoreRepositoryError>;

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
