use std::sync::Arc;

use validator::Validate;

use crate::{
    application::{errors::CoreUsecaseError, ports::payout_repo::PayoutRepository},
    domain::payout::{CreatePayout, PayoutDetails},
};

pub struct PayoutUsecase {
    repository: Arc<dyn PayoutRepository>,
}

impl PayoutUsecase {
    pub fn new(repository: Arc<dyn PayoutRepository>) -> Self {
        Self { repository }
    }

    pub async fn create(
        &self,
        merchant_id: &str,
        idempotency_key: &str,
        request: CreatePayout,
    ) -> Result<PayoutDetails, CoreUsecaseError> {
        request.validate()?;
        Ok(self
            .repository
            .create(merchant_id, idempotency_key, &request)
            .await?)
    }

    pub async fn get(
        &self,
        merchant_id: &str,
        id: &str,
    ) -> Result<PayoutDetails, CoreUsecaseError> {
        self.repository
            .find(merchant_id, id)
            .await?
            .ok_or(CoreUsecaseError::NotFound)
    }

    pub async fn list(&self, merchant_id: &str) -> Result<Vec<PayoutDetails>, CoreUsecaseError> {
        Ok(self.repository.list(merchant_id).await?)
    }
}
