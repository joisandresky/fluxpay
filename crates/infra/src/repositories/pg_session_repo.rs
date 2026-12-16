use fluxpay_core::{
    application::{errors::CoreRepositoryError, ports::session_repo::SessionRepository},
    domain::session::Session,
};
use sqlx::PgPool;

use crate::repositories::map_sqlx_error;

#[derive(Clone)]
pub struct PgSessionRepository {
    pool: PgPool,
}

impl PgSessionRepository {
    pub fn new(pool: &PgPool) -> Self {
        Self { pool: pool.clone() }
    }
}

#[async_trait::async_trait]
impl SessionRepository for PgSessionRepository {
    async fn create_session(&self, session: &Session) -> Result<String, CoreRepositoryError> {
        sqlx::query!(
            "INSERT INTO sessions (id, user_id, token_hash, expires_at) VALUES ($1, $2, $3, $4)",
            session.id,
            session.user_id,
            session.token_hash,
            session.expires_at
        )
        .execute(&self.pool)
        .await
        .map_err(|err| map_sqlx_error(err, None))?;

        Ok(session.id.clone())
    }

    async fn get_session_by_token_hash(
        &self,
        token_hash: &str,
    ) -> Result<Option<Session>, CoreRepositoryError> {
        let session = sqlx::query_as!(
            Session,
            "SELECT * FROM sessions WHERE token_hash = $1 AND expires_at > NOW() AND revoked_at IS NULL",
            token_hash
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(|err| map_sqlx_error(err, None))?;

        Ok(session)
    }

    async fn revoke_session(&self, session_id: &str) -> Result<(), CoreRepositoryError> {
        sqlx::query!(
            "UPDATE sessions SET revoked_at = NOW() WHERE id = $1",
            session_id
        )
        .execute(&self.pool)
        .await
        .map_err(|err| map_sqlx_error(err, None))?;

        Ok(())
    }
}
