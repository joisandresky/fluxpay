use thiserror::Error;
use validator::ValidationErrors;

use crate::application::ports::{password_hasher::PasswordHashingError, session_tokenizer::SessionTokenGenerationError};

#[derive(Debug, Error)]
pub enum CoreRepositoryError {
    #[error("db: conflict")]
    Conflict,
    #[error("db: unavaialble")]
    Unavailable,
    #[error("db: unexpected")]
    Unexpected,
}

#[derive(Debug, Error)]
pub enum CoreUsecaseError {
    #[error(transparent)]
    RepositoryError(#[from] CoreRepositoryError),

    #[error(transparent)]
    PasswordHashingError(#[from] PasswordHashingError),

    #[error(transparent)]
    SessionTokenizerError(#[from] SessionTokenGenerationError),

    #[error(transparent)]
    ValidationErrors(#[from] ValidationErrors),

    #[error("email already registered")]
    EmailAlreadyRegistered,

    #[error("merchant email already exists")]
    MerchantEmailAlreadyExists,

    #[error("invalid email")]
    InvalidEmail,

    #[error("invalid credentials")]
    InvalidCredentials,

    #[error("invalid session")]
    InvalidSession,
}
