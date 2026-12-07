use fluxpay_core::{
    application::{errors::CoreRepositoryError, ports::api_key_repo::ApiKeyRepository},
    domain::api_key::{ApiKey, NewApiKey},
};
use sqlx::PgPool;

use super::map_sqlx_error;

pub struct PgApiKeyRepository(PgPool);

impl PgApiKeyRepository {
    pub fn new(pool: PgPool) -> Self {
        Self(pool)
    }
}

#[async_trait::async_trait]
impl ApiKeyRepository for PgApiKeyRepository {
    async fn create(
        &self,
        merchant_id: &str,
        actor_id: &str,
        key: &NewApiKey,
    ) -> Result<Option<ApiKey>, CoreRepositoryError> {
        sqlx::query_as!(
            ApiKey,
            r#"
            INSERT INTO api_keys (id, merchant_id, prefix, key_hash, scopes)
            SELECT $3, m.id, $4, $5, $6
            FROM merchants AS m
            JOIN merchant_memberships AS actor ON actor.merchant_id = m.id
            JOIN users AS u ON u.id = actor.user_id
            WHERE m.id = $1 AND actor.user_id = $2 AND actor.role = 'owner'
              AND m.deleted_at IS NULL AND u.deleted_at IS NULL
            RETURNING id, merchant_id, prefix, scopes, created_at, revoked_at
            "#,
            merchant_id,
            actor_id,
            key.id,
            key.prefix,
            key.key_hash,
            &key.scopes,
        )
        .fetch_optional(&self.0)
        .await
        .map_err(|error| map_sqlx_error(error, None))
    }

    async fn list(
        &self,
        merchant_id: &str,
        actor_id: &str,
    ) -> Result<Vec<ApiKey>, CoreRepositoryError> {
        sqlx::query_as!(
            ApiKey,
            r#"
            SELECT k.id, k.merchant_id, k.prefix, k.scopes, k.created_at, k.revoked_at
            FROM api_keys AS k
            JOIN merchants AS m ON m.id = k.merchant_id
            JOIN merchant_memberships AS actor ON actor.merchant_id = m.id
            JOIN users AS u ON u.id = actor.user_id
            WHERE m.id = $1 AND actor.user_id = $2 AND actor.role = 'owner'
              AND m.deleted_at IS NULL AND u.deleted_at IS NULL
            ORDER BY k.created_at DESC, k.id DESC
            "#,
            merchant_id,
            actor_id,
        )
        .fetch_all(&self.0)
        .await
        .map_err(|error| map_sqlx_error(error, None))
    }

    async fn revoke(
        &self,
        merchant_id: &str,
        actor_id: &str,
        key_id: &str,
    ) -> Result<bool, CoreRepositoryError> {
        let result = sqlx::query!(
            r#"
            UPDATE api_keys AS k SET revoked_at = COALESCE(k.revoked_at, NOW())
            FROM merchants AS m
            JOIN merchant_memberships AS actor ON actor.merchant_id = m.id
            JOIN users AS u ON u.id = actor.user_id
            WHERE k.merchant_id = m.id AND m.id = $1 AND k.id = $3
              AND actor.user_id = $2 AND actor.role = 'owner'
              AND m.deleted_at IS NULL AND u.deleted_at IS NULL
            "#,
            merchant_id,
            actor_id,
            key_id,
        )
        .execute(&self.0)
        .await
        .map_err(|error| map_sqlx_error(error, None))?;

        Ok(result.rows_affected() == 1)
    }

    async fn find_active_by_hash(&self, hash: &str) -> Result<Option<ApiKey>, CoreRepositoryError> {
        sqlx::query_as!(
            ApiKey,
            r#"
            SELECT k.id, k.merchant_id, k.prefix, k.scopes, k.created_at, k.revoked_at
            FROM api_keys AS k
            JOIN merchants AS m ON m.id = k.merchant_id
            WHERE k.key_hash = $1 AND k.revoked_at IS NULL AND m.deleted_at IS NULL
            "#,
            hash,
        )
        .fetch_optional(&self.0)
        .await
        .map_err(|error| map_sqlx_error(error, None))
    }
}
