use std::sync::Arc;

use chrono::{Duration, Utc};
use ulid::Ulid;
use validator::Validate;

use crate::{
    application::{
        errors::{CoreRepositoryError, CoreUsecaseError},
        ports::{payment_repo::PaymentRepository, session_tokenizer::SessionTokenizer},
    },
    domain::{
        api_key::ApiKey,
        payment::{
            CreatePayment, INITIAL_PAYMENT_STATUS, INITIAL_PAYMENT_VERSION, NewPaymentIntent,
            PaymentCreated,
        },
    },
};

pub struct PaymentUsecase {
    repository: Arc<dyn PaymentRepository>,
    tokenizer: Arc<dyn SessionTokenizer>,
    checkout_base_url: String,
}

impl PaymentUsecase {
    pub fn new(
        repository: Arc<dyn PaymentRepository>,
        tokenizer: Arc<dyn SessionTokenizer>,
        checkout_base_url: &str,
    ) -> Self {
        Self {
            repository,
            tokenizer,
            checkout_base_url: checkout_base_url.trim_end_matches('/').to_owned(),
        }
    }

    pub async fn create(
        &self,
        key: &ApiKey,
        mut request: CreatePayment,
    ) -> Result<PaymentCreated, CoreUsecaseError> {
        request.order_ref = request.order_ref.trim().to_owned();
        request.validate()?;

        let token = self.tokenizer.generate()?;
        let token_hash = self.tokenizer.hash(&token);
        let checkout_id = Ulid::generate().to_string();
        let intent = NewPaymentIntent {
            id: Ulid::generate().to_string(),
            request,
            expires_at: Utc::now() + Duration::minutes(30),
        };

        let expires_at = self
            .repository
            .create_with_checkout(key, &intent, &checkout_id, &token_hash)
            .await
            .map_err(|error| match error {
                CoreRepositoryError::Conflict => CoreUsecaseError::PaymentOrderAlreadyExists,
                other => other.into(),
            })?
            .ok_or(CoreUsecaseError::InvalidCredentials)?;

        Ok(PaymentCreated {
            id: intent.id,
            order_ref: intent.request.order_ref,
            amount: intent.request.amount,
            currency: intent.request.currency,
            capture_mode: intent.request.capture_mode,
            status: INITIAL_PAYMENT_STATUS,
            checkout_url: format!("{}/checkout/{token}", self.checkout_base_url),
            expires_at,
            version: INITIAL_PAYMENT_VERSION,
        })
    }
}
