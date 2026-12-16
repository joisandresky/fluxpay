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
            CreatePayment, NewPaymentIntent, PaymentCreated, PaymentCursor, PaymentDetail,
            PaymentDetails, PaymentFilters,
        },
    },
};

pub struct PaymentUsecase {
    repository: Arc<dyn PaymentRepository>,
    tokenizer: Arc<dyn SessionTokenizer>,
    checkout_base_url: String,
    fee_bps: i32,
}

impl PaymentUsecase {
    pub fn new(
        repository: Arc<dyn PaymentRepository>,
        tokenizer: Arc<dyn SessionTokenizer>,
        checkout_base_url: &str,
        fee_bps: i32,
    ) -> Self {
        Self {
            repository,
            tokenizer,
            checkout_base_url: checkout_base_url.trim_end_matches('/').to_owned(),
            fee_bps,
        }
    }

    pub async fn create(
        &self,
        key: &ApiKey,
        idempotency_key: &str,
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
            fee_bps: self.fee_bps,
        };

        self.repository
            .create_with_checkout(
                key,
                idempotency_key,
                &intent,
                &checkout_id,
                &token_hash,
                format!("{}/checkout/{token}", self.checkout_base_url),
            )
            .await
            .map_err(|error| match error {
                CoreRepositoryError::Conflict => CoreUsecaseError::PaymentOrderAlreadyExists,
                other => other.into(),
            })?
            .ok_or(CoreUsecaseError::InvalidCredentials)
    }

    pub async fn get(
        &self,
        merchant_id: &str,
        id: &str,
    ) -> Result<PaymentDetail, CoreUsecaseError> {
        self.repository
            .find_detail(merchant_id, id)
            .await?
            .ok_or(CoreUsecaseError::NotFound)
    }

    pub async fn list(
        &self,
        merchant_id: &str,
        filters: &PaymentFilters,
    ) -> Result<(Vec<PaymentDetails>, Option<PaymentCursor>), CoreUsecaseError> {
        let mut payments = self.repository.list(merchant_id, filters).await?;
        let limit = usize::from(filters.limit);

        let cursor = if payments.len() > limit {
            payments.truncate(limit);
            payments.last().map(|last| PaymentCursor {
                created_at: last.created_at,
                id: last.id.clone(),
            })
        } else {
            None
        };

        Ok((payments, cursor))
    }
}
