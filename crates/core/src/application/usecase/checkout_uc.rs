use std::sync::Arc;

use chrono::Utc;

use crate::{
    application::ports::{
        checkout_repo::{CheckoutConfirmationError, CheckoutRepository, CheckoutRouting},
        session_tokenizer::SessionTokenizer,
    },
    domain::{
        checkout::{CheckoutAcceptance, CheckoutContext, CheckoutInfo},
        payment::{CaptureMode, PaymentMethod},
    },
};

pub struct CheckoutUsecase {
    repository: Arc<dyn CheckoutRepository>,
    tokenizer: Arc<dyn SessionTokenizer>,
    routing: Arc<dyn CheckoutRouting>,
}

impl CheckoutUsecase {
    pub fn new(
        repository: Arc<dyn CheckoutRepository>,
        tokenizer: Arc<dyn SessionTokenizer>,
        routing: Arc<dyn CheckoutRouting>,
    ) -> Self {
        Self {
            repository,
            tokenizer,
            routing,
        }
    }

    pub async fn get(&self, token: &str) -> Result<CheckoutInfo, CheckoutConfirmationError> {
        self.repository
            .find(&self.token_hash(token)?)
            .await?
            .ok_or(CheckoutConfirmationError::NotFound)
    }

    pub async fn context(&self, token: &str) -> Result<CheckoutContext, CheckoutConfirmationError> {
        let checkout = self.get(token).await?;
        let mut methods = Vec::new();

        if checkout.status == "REQUIRES_PAYMENT" && checkout.expires_at > Utc::now() {
            let mode = if checkout.capture_mode == "MANUAL" {
                CaptureMode::Manual
            } else {
                CaptureMode::Automatic
            };
            for method in [
                PaymentMethod::CardTest,
                PaymentMethod::VaTest,
                PaymentMethod::QrTest,
            ] {
                if (mode == CaptureMode::Automatic || method == PaymentMethod::CardTest)
                    && self
                        .routing
                        .supports(&checkout.merchant_id, method, mode)
                        .await?
                {
                    methods.push(method);
                }
            }
        }

        Ok(CheckoutContext { checkout, methods })
    }

    pub async fn confirm(
        &self,
        token: &str,
        method: PaymentMethod,
    ) -> Result<CheckoutAcceptance, CheckoutConfirmationError> {
        self.repository
            .confirm(&self.token_hash(token)?, method)
            .await
    }

    fn token_hash(&self, token: &str) -> Result<String, CheckoutConfirmationError> {
        if token.len() != 43
            || !token
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            return Err(CheckoutConfirmationError::NotFound);
        }

        Ok(self.tokenizer.hash(token))
    }
}
