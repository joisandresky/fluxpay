use crate::{
    application::errors::CoreRepositoryError,
    domain::webhook::{
        CreateWebhookEndpoint, UpdateWebhookEndpoint, WebhookAttemptDetails,
        WebhookDeliveryDetails, WebhookEndpointDetails, WebhookEndpointSecret,
    },
};

#[async_trait::async_trait]
pub trait WebhookRepository: Send + Sync {
    async fn list_endpoints(
        &self,
        merchant_id: &str,
    ) -> Result<Vec<WebhookEndpointDetails>, CoreRepositoryError>;

    async fn create_endpoint(
        &self,
        merchant_id: &str,
        request: &CreateWebhookEndpoint,
        secret: &str,
    ) -> Result<WebhookEndpointSecret, CoreRepositoryError>;

    async fn update_endpoint(
        &self,
        merchant_id: &str,
        id: &str,
        request: &UpdateWebhookEndpoint,
    ) -> Result<Option<WebhookEndpointDetails>, CoreRepositoryError>;

    async fn delete_endpoint(
        &self,
        merchant_id: &str,
        id: &str,
    ) -> Result<bool, CoreRepositoryError>;

    async fn rotate_secret(
        &self,
        merchant_id: &str,
        id: &str,
        secret: &str,
    ) -> Result<Option<WebhookEndpointSecret>, CoreRepositoryError>;

    async fn list_deliveries(
        &self,
        merchant_id: &str,
        endpoint_id: Option<&str>,
        event_type: Option<&str>,
    ) -> Result<Vec<WebhookDeliveryDetails>, CoreRepositoryError>;

    async fn find_delivery(
        &self,
        merchant_id: &str,
        id: &str,
    ) -> Result<Option<WebhookDeliveryDetails>, CoreRepositoryError>;

    async fn list_attempts(
        &self,
        merchant_id: &str,
        delivery_id: &str,
    ) -> Result<Vec<WebhookAttemptDetails>, CoreRepositoryError>;

    async fn replay_delivery(
        &self,
        merchant_id: &str,
        id: &str,
    ) -> Result<Option<WebhookDeliveryDetails>, CoreRepositoryError>;

    async fn send_test_delivery(
        &self,
        merchant_id: &str,
        endpoint_id: &str,
        actor_id: Option<&str>,
    ) -> Result<Option<WebhookDeliveryDetails>, CoreRepositoryError>;
}
