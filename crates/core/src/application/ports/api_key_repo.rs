use crate::{
    application::errors::CoreRepositoryError,
    domain::api_key::{ApiKey, NewApiKey},
};

#[async_trait::async_trait]
pub trait ApiKeyRepository: Send + Sync {
    async fn create(
        &self,
        merchant_id: &str,
        actor_id: &str,
        key: &NewApiKey,
    ) -> Result<Option<ApiKey>, CoreRepositoryError>;

    async fn list(
        &self,
        merchant_id: &str,
        actor_id: &str,
    ) -> Result<Vec<ApiKey>, CoreRepositoryError>;

    async fn revoke(
        &self,
        merchant_id: &str,
        actor_id: &str,
        key_id: &str,
    ) -> Result<bool, CoreRepositoryError>;

    async fn find_active_by_hash(&self, hash: &str) -> Result<Option<ApiKey>, CoreRepositoryError>;
}
