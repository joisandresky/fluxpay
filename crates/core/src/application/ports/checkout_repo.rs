use crate::{
    application::errors::CoreRepositoryError,
    domain::{
        checkout::{CheckoutAcceptance, CheckoutInfo},
        payment::{CaptureMode, PaymentMethod},
    },
};

#[derive(Debug, thiserror::Error)]
pub enum CheckoutConfirmationError {
    #[error("checkout not found")]
    NotFound,
    #[error("invalid checkout payment method")]
    InvalidMethod,
    #[error("no eligible provider")]
    NoProvider,
    #[error(transparent)]
    Repository(#[from] CoreRepositoryError),
}

#[async_trait::async_trait]
pub trait CheckoutRepository: Send + Sync {
    async fn find(&self, token_hash: &str) -> Result<Option<CheckoutInfo>, CoreRepositoryError>;

    async fn confirm(
        &self,
        token_hash: &str,
        method: PaymentMethod,
    ) -> Result<CheckoutAcceptance, CheckoutConfirmationError>;
}

pub trait CheckoutRouting: Send + Sync {
    fn supports(&self, method: PaymentMethod, mode: CaptureMode) -> bool;
}
