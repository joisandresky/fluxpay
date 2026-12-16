use thiserror::Error;
use validator::ValidationErrors;

use crate::application::ports::{
    password_hasher::PasswordHashingError, session_tokenizer::SessionTokenGenerationError,
};

#[derive(Debug, Error)]
pub enum CoreRepositoryError {
    #[error("idempotency key already used for a different request")]
    IdempotencyConflict,

    #[error("db: conflict")]
    Conflict,
    #[error("state conflict")]
    StateConflict,
    #[error("insufficient balance")]
    InsufficientBalance,
    #[error("refund exceeds captured amount")]
    RefundExceedsCapture,
    #[error("payment is not captured")]
    PaymentNotCaptured,
    #[error("webhook URL is not allowed")]
    WebhookUrlNotAllowed,
    #[error("provider callback signature is invalid")]
    ProviderSignatureInvalid,
    #[error("unknown provider")]
    UnknownProvider,
    #[error("not found")]
    NotFound,
    #[error("db: unavaialble")]
    Unavailable,
    #[error("db: unexpected")]
    Unexpected,
}

#[derive(Debug, Error)]
pub enum CoreUsecaseError {
    #[error("payment order already exists")]
    PaymentOrderAlreadyExists,

    #[error("invalid webhook endpoint")]
    InvalidWebhookEndpoint,

    #[error("invalid query")]
    InvalidQuery,

    #[error("invalid API key scopes")]
    InvalidApiKeyScopes,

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

    #[error("data not found")]
    NotFound,

    #[error("user not found")]
    UserNotFound,

    #[error("insufficient permissions")]
    Forbidden,

    #[error("owner membership required")]
    OwnerMembershipRequired,

    #[error("user already have membership")]
    UserAlreadyHasMembership,

    #[error("owner membership cannot be removed")]
    OwnerMembershipProtected,
}
