use fluxpay_core::{
    application::{errors::CoreRepositoryError, ports::user_repo::UserRepository},
    domain::user::{User, UserResponse},
};
use sqlx::PgPool;

#[derive(Clone)]
pub struct PgUserRepository {
    db_pool: PgPool,
}

impl PgUserRepository {
    pub fn new(db_pool: &PgPool) -> Self {
        Self {
            db_pool: db_pool.clone(),
        }
    }
}

#[async_trait::async_trait]
impl UserRepository for PgUserRepository {
    async fn get_user_by_email(&self, email: &str) -> Result<Option<User>, CoreRepositoryError> {
        let user = sqlx::query_as!(
            User,
            "SELECT * FROM users where email = $1 and deleted_at IS NULL",
            email
        )
        .fetch_optional(&self.db_pool)
        .await
        .map_err(|error| super::map_sqlx_error(error, None))?;

        Ok(user)
    }

    async fn create_user(&self, user: User) -> Result<UserResponse, CoreRepositoryError> {
        let resp = sqlx::query_as!(UserResponse,
            "INSERT INTO users (id, email, password_hash) VALUES ($1, $2, $3) RETURNING id, email, created_at",
            user.id,
            user.email,
            user.password_hash
        )
        .fetch_one(&self.db_pool)
        .await
        .map_err(|error| super::map_sqlx_error(error, Some("users_email_key")))?;

        Ok(resp)
    }

    async fn get_user_by_id(&self, user_id: &str) -> Result<Option<User>, CoreRepositoryError> {
        let user = sqlx::query_as!(
            User,
            "SELECT * FROM users where id = $1 and deleted_at IS NULL",
            user_id
        )
        .fetch_optional(&self.db_pool)
        .await
        .map_err(|error| super::map_sqlx_error(error, None))?;

        Ok(user)
    }
}
