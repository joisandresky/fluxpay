use crate::{
    application::errors::CoreRepositoryError,
    domain::merchant::{Merchant, MerchantInfo, MerchantMember, MerchantRole},
};

#[async_trait::async_trait]
pub trait MerchantRepository: Send + Sync {
    async fn get_member_role(
        &self,
        merchant_id: &str,
        user_id: &str,
    ) -> Result<Option<MerchantRole>, CoreRepositoryError>;

    async fn list_memberships(
        &self,
        user_id: &str,
    ) -> Result<Vec<MerchantInfo>, CoreRepositoryError>;
    async fn get_members_by_merchant_id(
        &self,
        merchant_id: &str,
        user_id: &str,
    ) -> Result<Vec<MerchantMember>, CoreRepositoryError>;
    async fn get_merchant_by_id(
        &self,
        merchant_id: &str,
        user_id: &str,
    ) -> Result<Option<Merchant>, CoreRepositoryError>;
    async fn create_with_owner(
        &self,
        user_id: &str,
        merchant: Merchant,
    ) -> Result<Merchant, CoreRepositoryError>;
    async fn add_viewer(
        &self,
        merchant_id: &str,
        actor_user_id: &str,
        member_user_id: &str,
    ) -> Result<bool, CoreRepositoryError>;

    async fn remove_viewer(
        &self,
        merchant_id: &str,
        actor_user_id: &str,
        member_user_id: &str,
    ) -> Result<bool, CoreRepositoryError>;
}
