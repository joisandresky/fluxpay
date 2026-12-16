use std::sync::Arc;

use chrono::{Duration, Utc};
use ulid::Ulid;
use validator::Validate;

use crate::{
    application::{
        errors::{CoreRepositoryError, CoreUsecaseError},
        ports::{payment_repo::PaymentRepository, session_tokenizer::SessionTokenizer},
    },
    domain::payment::{
        CreatePayment, NewPaymentIntent, PaymentCreated, PaymentCreationActor, PaymentCursor,
        PaymentDetail, PaymentDetails, PaymentFilters,
    },
    utils::csv::escape_csv_cell,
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
        actor: &PaymentCreationActor,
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
                actor,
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

    pub async fn export_csv(
        &self,
        merchant_id: &str,
        mut filters: PaymentFilters,
    ) -> Result<String, CoreUsecaseError> {
        filters.limit = 100;
        filters.cursor = None;
        let mut csv = String::from(
            "id,order_ref,amount,currency,capture_mode,description,status,version,created_at,expires_at\n",
        );
        let mut exported = 0usize;
        loop {
            let (rows, cursor) = self.list(merchant_id, &filters).await?;
            for row in rows {
                let cells = [
                    row.id,
                    row.order_ref,
                    row.amount.to_string(),
                    row.currency,
                    row.capture_mode,
                    row.description.unwrap_or_default(),
                    row.status,
                    row.version.to_string(),
                    row.created_at.to_rfc3339(),
                    row.expires_at.to_rfc3339(),
                ];
                csv.push_str(
                    &cells
                        .iter()
                        .map(|cell| escape_csv_cell(cell))
                        .collect::<Vec<_>>()
                        .join(","),
                );
                csv.push('\n');
                exported += 1;
                if exported >= 10_000 {
                    return Ok(csv);
                }
            }
            match cursor {
                Some(cursor) => filters.cursor = Some(cursor),
                None => break,
            }
        }
        Ok(csv)
    }
}
