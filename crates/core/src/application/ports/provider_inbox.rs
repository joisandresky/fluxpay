use crate::application::errors::CoreRepositoryError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InboxAcceptance {
    Accepted,
    Duplicate,
    Quarantined,
}

#[async_trait::async_trait]
pub trait ProviderInboxRepository: Send + Sync {
    async fn ingest(
        &self,
        provider_id: &str,
        headers: &[(String, String)],
        raw_body: Vec<u8>,
    ) -> Result<InboxAcceptance, CoreRepositoryError>;
}
