use std::sync::Arc;

use validator::Validate;

use super::merchant_access::require_merchant_owner;

use crate::{
    application::{
        errors::{CoreRepositoryError, CoreUsecaseError},
        ports::{merchant_repo::MerchantRepository, user_repo::UserRepository},
    },
    domain::merchant::{
        AddMember, CreateMerchant, Merchant, MerchantInfo, MerchantMember, MerchantRole,
    },
};

#[derive(Clone)]
pub struct MerchantUsecase {
    merchant_repo: Arc<dyn MerchantRepository>,
    user_repo: Arc<dyn UserRepository>,
}

impl MerchantUsecase {
    pub fn new(
        merchant_repo: Arc<dyn MerchantRepository>,
        user_repo: Arc<dyn UserRepository>,
    ) -> Self {
        Self {
            merchant_repo,
            user_repo,
        }
    }

    pub async fn member_role(
        &self,
        merchant_id: &str,
        user_id: &str,
    ) -> Result<Option<MerchantRole>, CoreUsecaseError> {
        Ok(self
            .merchant_repo
            .get_member_role(merchant_id, user_id)
            .await?)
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
        user_id: &str,
    ) -> Result<Vec<MerchantMember>, CoreUsecaseError> {
        require_merchant_owner(self.merchant_repo.as_ref(), merchant_id, user_id).await?;

        let members = self
            .merchant_repo
            .get_members_by_merchant_id(merchant_id, user_id)
            .await?;

        Ok(members)
    }

    pub async fn get_merchant_by_id(
        &self,
        merchant_id: &str,
        user_id: &str,
    ) -> Result<Merchant, CoreUsecaseError> {
        let merchant = self
            .merchant_repo
            .get_merchant_by_id(merchant_id, user_id)
            .await?
            .ok_or(CoreUsecaseError::NotFound)?;

        Ok(merchant)
    }

    pub async fn create_with_owner(
        &self,
        user_id: &str,
        req: CreateMerchant,
    ) -> Result<Merchant, CoreUsecaseError> {
        let mut req = req;
        req.name = req.name.trim().to_string();
        req.validate()?;

        let merchant = self
            .merchant_repo
            .create_with_owner(user_id, req.into())
            .await
            .map_err(|e| match e {
                CoreRepositoryError::Conflict => CoreUsecaseError::MerchantEmailAlreadyExists,
                _ => CoreUsecaseError::RepositoryError(e),
            })?;

        Ok(merchant)
    }

    pub async fn add_merchant_member(
        &self,
        user_id: &str,
        merchant_id: &str,
        req: AddMember,
    ) -> Result<MerchantMember, CoreUsecaseError> {
        require_merchant_owner(self.merchant_repo.as_ref(), merchant_id, user_id).await?;

        let mut req = req;
        req.email = req.email.trim().to_lowercase();
        req.validate()?;

        let user = self
            .user_repo
            .get_user_by_email(&req.email)
            .await?
            .ok_or(CoreUsecaseError::UserNotFound)?;

        let added = self
            .merchant_repo
            .add_viewer(merchant_id, user_id, &user.id)
            .await
            .map_err(|error| match error {
                CoreRepositoryError::Conflict => CoreUsecaseError::UserAlreadyHasMembership,
                other => CoreUsecaseError::RepositoryError(other),
            })?;

        if !added {
            return Err(CoreUsecaseError::NotFound);
        }

        Ok(MerchantMember {
            email: req.email,
            user_id: user.id,
            role: MerchantRole::Viewer.to_string(),
        })
    }

    pub async fn remove_merchant_member(
        &self,
        user_id: &str,
        merchant_id: &str,
        member_user_id: &str,
    ) -> Result<(), CoreUsecaseError> {
        require_merchant_owner(self.merchant_repo.as_ref(), merchant_id, user_id).await?;

        if user_id == member_user_id {
            return Err(CoreUsecaseError::OwnerMembershipProtected);
        }

        if !self
            .merchant_repo
            .remove_viewer(merchant_id, user_id, member_user_id)
            .await?
        {
            return Err(CoreUsecaseError::NotFound);
        }

        Ok(())
    }
}
