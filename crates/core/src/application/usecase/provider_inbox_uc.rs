use std::sync::Arc;

use crate::application::{
    errors::CoreRepositoryError,
    ports::provider_inbox::{InboxAcceptance, ProviderInboxRepository},
};

pub struct ProviderInboxUsecase {
    repository: Arc<dyn ProviderInboxRepository>,
}

impl ProviderInboxUsecase {
    pub fn new(repository: Arc<dyn ProviderInboxRepository>) -> Self {
        Self { repository }
    }

    pub async fn ingest(
        &self,
        provider_id: &str,
        headers: &[(String, String)],
        raw_body: Vec<u8>,
    ) -> Result<InboxAcceptance, CoreRepositoryError> {
        self.repository.ingest(provider_id, headers, raw_body).await
    }
}
