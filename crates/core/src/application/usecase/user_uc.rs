use std::sync::Arc;

use validator::{Validate};

use crate::{
    application::{
        errors::{CoreRepositoryError, CoreUsecaseError},
        ports::{password_hasher::PasswordHasher, user_repo::UserRepository},
    },
    domain::user::{CreateUser, User, UserResponse},
};

#[derive(Clone)]
pub struct UserUsecase {
    user_repo: Arc<dyn UserRepository>,
    password_hasher: Arc<dyn PasswordHasher>,
}

impl UserUsecase {
    pub fn new(
        user_repo: Arc<dyn UserRepository>,
        password_hasher: Arc<dyn PasswordHasher>,
    ) -> Self {
        Self {
            user_repo,
            password_hasher,
        }
    }

    pub async fn register_user(&self, req: CreateUser) -> Result<UserResponse, CoreUsecaseError> {
        let mut req = req;
        req.email = req.email.trim().to_lowercase();
        req.validate()?;

        if self.user_repo.get_user_by_email(&req.email).await?.is_some() {
            return Err(CoreUsecaseError::EmailAlreadyRegistered);
        }

        let hashed_password = self.password_hasher.hash(&req.password)?;
        let user = User::new(&req.email, &hashed_password);

        let user = self.user_repo.create_user(user).await.map_err(|err| match err {
            CoreRepositoryError::Conflict => CoreUsecaseError::EmailAlreadyRegistered,
            cerr => CoreUsecaseError::RepositoryError(cerr),
        })?;

        Ok(user)
    }
}
