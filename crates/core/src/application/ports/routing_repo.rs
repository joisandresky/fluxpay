use crate::{
    application::errors::CoreRepositoryError,
    domain::routing::{RoutingRuleInput, RoutingView},
};

#[derive(Debug, thiserror::Error)]
pub enum RoutingError {
    #[error("routing configuration version conflict")]
    VersionConflict,
    #[error("unknown routing provider: {0}")]
    UnknownProvider(String),
    #[error("invalid routing rules: {0}")]
    InvalidRules(String),
    #[error(transparent)]
    Repository(#[from] CoreRepositoryError),
}

#[async_trait::async_trait]
pub trait RoutingRepository: Send + Sync {
    async fn get(&self, merchant_id: &str) -> Result<RoutingView, RoutingError>;

    async fn update(
        &self,
        merchant_id: &str,
        actor_id: Option<&str>,
        expected_version: u32,
        rules: &[RoutingRuleInput],
    ) -> Result<RoutingView, RoutingError>;
}
