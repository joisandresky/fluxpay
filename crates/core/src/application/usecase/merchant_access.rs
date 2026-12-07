use crate::{
    application::{errors::CoreUsecaseError, ports::merchant_repo::MerchantRepository},
    domain::merchant::MerchantRole,
};

pub(super) async fn require_merchant_owner(
    repo: &dyn MerchantRepository,
    merchant_id: &str,
    actor_id: &str,
) -> Result<(), CoreUsecaseError> {
    match repo.get_member_role(merchant_id, actor_id).await? {
        Some(MerchantRole::Owner) => Ok(()),
        Some(MerchantRole::Viewer) => Err(CoreUsecaseError::OwnerMembershipRequired),
        None => Err(CoreUsecaseError::NotFound),
    }
}
