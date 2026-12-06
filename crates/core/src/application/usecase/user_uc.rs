use std::sync::Arc;

use validator::Validate;

use crate::{
    application::{
        errors::{CoreRepositoryError, CoreUsecaseError},
        ports::{
            merchant_repo::MerchantRepository, password_hasher::PasswordHasher,
            session_repo::SessionRepository, session_tokenizer::SessionTokenizer,
            user_repo::UserRepository,
        },
    },
    domain::{
        session::{MeResponse, Session},
        user::{AuthLogin, CreateUser, User, UserResponse},
    },
};

#[derive(Clone)]
pub struct UserUsecase {
    user_repo: Arc<dyn UserRepository>,
    session_repo: Arc<dyn SessionRepository>,
    merchant_repo: Arc<dyn MerchantRepository>,
    password_hasher: Arc<dyn PasswordHasher>,
    session_tokenizer: Arc<dyn SessionTokenizer>,
}

impl UserUsecase {
    pub fn new(
        user_repo: Arc<dyn UserRepository>,
        session_repo: Arc<dyn SessionRepository>,
        merchant_repo: Arc<dyn MerchantRepository>,
        password_hasher: Arc<dyn PasswordHasher>,
        session_tokenizer: Arc<dyn SessionTokenizer>,
    ) -> Self {
        Self {
            user_repo,
            session_repo,
            merchant_repo,
            password_hasher,
            session_tokenizer,
        }
    }

    pub async fn register_user(&self, req: CreateUser) -> Result<UserResponse, CoreUsecaseError> {
        let mut req = req;
        req.email = req.email.trim().to_lowercase();
        req.validate()?;

        if self
            .user_repo
            .get_user_by_email(&req.email)
            .await?
            .is_some()
        {
            return Err(CoreUsecaseError::EmailAlreadyRegistered);
        }

        let hashed_password = self.password_hasher.hash(&req.password)?;
        let user = User::new(&req.email, &hashed_password);

        let user = self
            .user_repo
            .create_user(user)
            .await
            .map_err(|err| match err {
                CoreRepositoryError::Conflict => CoreUsecaseError::EmailAlreadyRegistered,
                cerr => CoreUsecaseError::RepositoryError(cerr),
            })?;

        Ok(user)
    }

    pub async fn authenticate_user(
        &self,
        req: AuthLogin,
    ) -> Result<(String, UserResponse), CoreUsecaseError> {
        let mut req = req;
        req.email = req.email.trim().to_lowercase();
        req.validate()?;

        let user = self
            .user_repo
            .get_user_by_email(&req.email)
            .await?
            .ok_or(CoreUsecaseError::InvalidCredentials)?;

        if !self
            .password_hasher
            .verify(&req.password, &user.password_hash)?
        {
            return Err(CoreUsecaseError::InvalidCredentials);
        }

        let token = self.session_tokenizer.generate()?;
        let token_hash = self.session_tokenizer.hash(&token);

        let session = Session::new(&user.id, &token_hash);

        self.session_repo.create_session(&session).await?;

        let user_response = UserResponse {
            id: user.id,
            email: user.email,
            created_at: user.created_at,
        };

        Ok((token, user_response))
    }

    pub async fn resolve_session(
        &self,
        token: &str,
    ) -> Result<Option<(String, UserResponse)>, CoreUsecaseError> {
        let token_hash = self.session_tokenizer.hash(token);

        let session = self
            .session_repo
            .get_session_by_token_hash(&token_hash)
            .await?;

        if let Some(session) = session {
            let user = self
                .user_repo
                .get_user_by_id(&session.user_id)
                .await?
                .ok_or(CoreUsecaseError::InvalidSession)?;

            let user_response = UserResponse {
                id: user.id,
                email: user.email,
                created_at: user.created_at,
            };

            Ok(Some((session.id, user_response)))
        } else {
            Ok(None)
        }
    }

    pub async fn get_me(
        &self,
        user_response: UserResponse,
    ) -> Result<MeResponse, CoreUsecaseError> {
        let memberships = self
            .merchant_repo
            .list_memberships(&user_response.id)
            .await?;
        Ok(MeResponse {
            user_response,
            memberships,
        })
    }

    pub async fn revoke_session(&self, session_id: &str) -> Result<(), CoreUsecaseError> {
        self.session_repo.revoke_session(session_id).await?;
        Ok(())
    }
}
