use crate::{
    application::errors::CoreRepositoryError,
    domain::user::{User, UserResponse},
};

#[async_trait::async_trait]
pub trait UserRepository: Send + Sync {
    async fn get_user_by_email(&self, email: &str) -> Result<Option<User>, CoreRepositoryError>;
    async fn create_user(&self, user: User) -> Result<UserResponse, CoreRepositoryError>;
    async fn get_user_by_id(&self, user_id: &str) -> Result<Option<User>, CoreRepositoryError>;
}
