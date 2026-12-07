use std::sync::Arc;

use validator::Validate;

use crate::{application::{errors::{CoreRepositoryError, CoreUsecaseError}, ports::merchant_repo::MerchantRepository}, domain::merchant::{CreateMerchant, Merchant, MerchantInfo, MerchantMember}};


#[derive(Clone)]
pub struct MerchantUsecase {
    merchant_repo: Arc<dyn MerchantRepository>,
}

impl MerchantUsecase {
    pub fn new(merchant_repo: Arc<dyn MerchantRepository>) -> Self {
        Self { merchant_repo }
    }

    pub async fn list_memberships(
        &self,
        user_id: &str,
    ) -> Result<Vec<MerchantInfo>, CoreUsecaseError> {
        let merchants = self.merchant_repo.list_memberships(user_id).await?;

        Ok(merchants)
    }

    pub async fn get_members_by_merchant_id(
        &self,
        merchant_id: &str,
    ) -> Result<Vec<MerchantMember>, CoreUsecaseError> {
        let members = self.merchant_repo.get_members_by_merchant_id(merchant_id).await?;

        Ok(members)
    }

    pub async fn create_with_owner(
        &self,
        user_id: &str,
        req: CreateMerchant,
    ) -> Result<Merchant, CoreUsecaseError> {
        let mut req = req;
        req.name = req.name.trim().to_string();
        req.validate()?;
        let merchant = self.merchant_repo.create_with_owner(user_id, req.into()).await.map_err(|e| match e {
            CoreRepositoryError::Conflict => CoreUsecaseError::MerchantEmailAlreadyExists,
            _ => CoreUsecaseError::RepositoryError(e),
        })?;

        Ok(merchant)
    }
}
