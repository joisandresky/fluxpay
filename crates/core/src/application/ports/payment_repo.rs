use crate::{
    application::errors::CoreRepositoryError,
    domain::{api_key::ApiKey, payment::NewPaymentIntent},
};

#[async_trait::async_trait]
pub trait PaymentRepository: Send + Sync {
    async fn create_with_checkout(
        &self,
        key: &ApiKey,
        intent: &NewPaymentIntent,
        checkout_id: &str,
        token_hash: &str,
    ) -> Result<Option<DateTime<Utc>>, CoreRepositoryError>;
}
use chrono::{DateTime, Utc};
