use crate::{application::errors::CoreRepositoryError, domain::merchant::{Merchant, MerchantInfo, MerchantMember}};

#[async_trait::async_trait]
pub trait MerchantRepository: Send + Sync {
    async fn list_memberships(
        &self,
        user_id: &str,
    ) -> Result<Vec<MerchantInfo>, CoreRepositoryError>;
    async fn get_members_by_merchant_id(
        &self,
        merchant_id: &str,
    ) -> Result<Vec<MerchantMember>, CoreRepositoryError>;
    async fn create_with_owner(&self, user_id: &str, merchant: Merchant) -> Result<Merchant, CoreRepositoryError>;
}
