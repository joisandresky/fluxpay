use crate::{application::errors::CoreRepositoryError, domain::session::Session};

#[async_trait::async_trait]
pub trait SessionRepository: Send + Sync {
    async fn create_session(&self, session: &Session) -> Result<String, CoreRepositoryError>;
    async fn get_session_by_token_hash(
        &self,
        token_hash: &str,
    ) -> Result<Option<Session>, CoreRepositoryError>;
    async fn revoke_session(&self, session_id: &str) -> Result<(), CoreRepositoryError>;
}
