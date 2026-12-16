use std::sync::Arc;

use url::Url;
use validator::Validate;

use crate::{
    application::{
        errors::{CoreRepositoryError, CoreUsecaseError},
        ports::{session_tokenizer::SessionTokenizer, webhook_repo::WebhookRepository},
    },
    domain::webhook::{
        CreateWebhookEndpoint, UpdateWebhookEndpoint, WEBHOOK_EVENT_TYPES, WebhookAttemptDetails,
        WebhookDeliveryDetails, WebhookEndpointDetails, WebhookEndpointSecret,
    },
};

pub struct WebhookUsecase {
    repository: Arc<dyn WebhookRepository>,
    tokenizer: Arc<dyn SessionTokenizer>,
    allowed_origins: Vec<String>,
}

impl WebhookUsecase {
    pub fn new(
        repository: Arc<dyn WebhookRepository>,
        tokenizer: Arc<dyn SessionTokenizer>,
        allowed_origins: Vec<String>,
    ) -> Self {
        Self {
            repository,
            tokenizer,
            allowed_origins,
        }
    }

    pub async fn list_endpoints(
        &self,
        merchant_id: &str,
    ) -> Result<Vec<WebhookEndpointDetails>, CoreUsecaseError> {
        Ok(self.repository.list_endpoints(merchant_id).await?)
    }

    pub async fn create_endpoint(
        &self,
        merchant_id: &str,
        request: CreateWebhookEndpoint,
    ) -> Result<WebhookEndpointSecret, CoreUsecaseError> {
        let request = CreateWebhookEndpoint {
            url: request.url.trim().to_owned(),
            event_types: request.event_types,
        };
        request.validate()?;
        self.validate_url(&request.url)?;
        let event_types = validate_event_types(&request.event_types)?;
        let request = CreateWebhookEndpoint {
            url: request.url,
            event_types,
        };
        let secret = format!("whsec_{}", self.tokenizer.generate()?);
        Ok(self
            .repository
            .create_endpoint(merchant_id, &request, &secret)
            .await?)
    }

    pub async fn update_endpoint(
        &self,
        merchant_id: &str,
        id: &str,
        request: UpdateWebhookEndpoint,
    ) -> Result<WebhookEndpointDetails, CoreUsecaseError> {
        let url = request.url.map(|url| url.trim().to_owned());
        if let Some(url) = &url {
            self.validate_url(url)?;
        }
        let event_types = request
            .event_types
            .map(|types| validate_event_types(&types))
            .transpose()?;
        self.repository
            .update_endpoint(
                merchant_id,
                id,
                &UpdateWebhookEndpoint {
                    url,
                    event_types,
                    enabled: request.enabled,
                },
            )
            .await?
            .ok_or(CoreUsecaseError::NotFound)
    }

    pub async fn delete_endpoint(
        &self,
        merchant_id: &str,
        id: &str,
    ) -> Result<(), CoreUsecaseError> {
        if self.repository.delete_endpoint(merchant_id, id).await? {
            Ok(())
        } else {
            Err(CoreUsecaseError::NotFound)
        }
    }

    pub async fn rotate_secret(
        &self,
        merchant_id: &str,
        id: &str,
    ) -> Result<WebhookEndpointSecret, CoreUsecaseError> {
        let secret = format!("whsec_{}", self.tokenizer.generate()?);
        self.repository
            .rotate_secret(merchant_id, id, &secret)
            .await?
            .ok_or(CoreUsecaseError::NotFound)
    }

    pub async fn list_deliveries(
        &self,
        merchant_id: &str,
        endpoint_id: Option<&str>,
        event_type: Option<&str>,
    ) -> Result<Vec<WebhookDeliveryDetails>, CoreUsecaseError> {
        Ok(self
            .repository
            .list_deliveries(merchant_id, endpoint_id, event_type)
            .await?)
    }

    pub async fn get_delivery(
        &self,
        merchant_id: &str,
        id: &str,
    ) -> Result<(WebhookDeliveryDetails, Vec<WebhookAttemptDetails>), CoreUsecaseError> {
        let delivery = self
            .repository
            .find_delivery(merchant_id, id)
            .await?
            .ok_or(CoreUsecaseError::NotFound)?;
        let attempts = self.repository.list_attempts(merchant_id, id).await?;
        Ok((delivery, attempts))
    }

    pub async fn replay_delivery(
        &self,
        merchant_id: &str,
        id: &str,
    ) -> Result<WebhookDeliveryDetails, CoreUsecaseError> {
        self.repository
            .replay_delivery(merchant_id, id)
            .await?
            .ok_or(CoreUsecaseError::NotFound)
    }

    pub async fn send_test_delivery(
        &self,
        merchant_id: &str,
        endpoint_id: &str,
        actor_id: Option<&str>,
    ) -> Result<WebhookDeliveryDetails, CoreUsecaseError> {
        self.repository
            .send_test_delivery(merchant_id, endpoint_id, actor_id)
            .await?
            .ok_or(CoreUsecaseError::NotFound)
    }

    fn validate_url(&self, raw: &str) -> Result<(), CoreRepositoryError> {
        if raw.len() > 2048 || raw.chars().any(char::is_whitespace) {
            return Err(CoreRepositoryError::WebhookUrlNotAllowed);
        }
        let url = Url::parse(raw).map_err(|_| CoreRepositoryError::WebhookUrlNotAllowed)?;
        if !matches!(url.scheme(), "http" | "https")
            || url.host().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
        {
            return Err(CoreRepositoryError::WebhookUrlNotAllowed);
        }
        let origin = format!(
            "{}://{}",
            url.scheme(),
            url.host_str()
                .map(|host| match url.port() {
                    Some(port) => format!("{host}:{port}"),
                    None => host.to_owned(),
                })
                .unwrap_or_default()
        );
        if !self
            .allowed_origins
            .iter()
            .any(|allowed| allowed == &origin)
        {
            return Err(CoreRepositoryError::WebhookUrlNotAllowed);
        }
        Ok(())
    }
}

fn validate_event_types(types: &[String]) -> Result<Vec<String>, CoreRepositoryError> {
    let mut seen = std::collections::HashSet::new();
    let mut result = Vec::with_capacity(types.len());
    for event_type in types {
        if !WEBHOOK_EVENT_TYPES.contains(&event_type.as_str()) || !seen.insert(event_type.clone()) {
            return Err(CoreRepositoryError::WebhookUrlNotAllowed);
        }
        result.push(event_type.clone());
    }
    if result.is_empty() {
        return Err(CoreRepositoryError::WebhookUrlNotAllowed);
    }
    Ok(result)
}
