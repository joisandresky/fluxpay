use crate::{application::errors::CoreRepositoryError, domain::merchant::MerchantInfo};

#[async_trait::async_trait]
pub trait MerchantRepository: Send + Sync {
    async fn list_memberships(
        &self,
        user_id: &str,
    ) -> Result<Vec<MerchantInfo>, CoreRepositoryError>;
}
