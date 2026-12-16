use std::sync::Arc;

use validator::Validate;

use crate::{
    application::{errors::CoreUsecaseError, ports::refund_repo::RefundRepository},
    domain::refund::{CreateRefund, RefundDetails},
    utils::csv::escape_csv_cell,
};

pub struct RefundUsecase {
    repository: Arc<dyn RefundRepository>,
}

impl RefundUsecase {
    pub fn new(repository: Arc<dyn RefundRepository>) -> Self {
        Self { repository }
    }

    pub async fn create(
        &self,
        merchant_id: &str,
        idempotency_key: &str,
        payment_id: &str,
        mut request: CreateRefund,
    ) -> Result<RefundDetails, CoreUsecaseError> {
        request.reason = request
            .reason
            .map(|reason| reason.trim().to_owned())
            .filter(|reason| !reason.is_empty());
        request.validate()?;

        Ok(self
            .repository
            .create(merchant_id, idempotency_key, payment_id, &request)
            .await?)
    }

    pub async fn get(
        &self,
        merchant_id: &str,
        id: &str,
    ) -> Result<RefundDetails, CoreUsecaseError> {
        self.repository
            .find(merchant_id, id)
            .await?
            .ok_or(CoreUsecaseError::NotFound)
    }

    pub async fn list(
        &self,
        merchant_id: &str,
        payment_id: Option<&str>,
    ) -> Result<Vec<RefundDetails>, CoreUsecaseError> {
        Ok(self.repository.list(merchant_id, payment_id).await?)
    }

    pub async fn export_csv(
        &self,
        merchant_id: &str,
        payment_id: Option<&str>,
    ) -> Result<String, CoreUsecaseError> {
        let refunds = self.repository.list(merchant_id, payment_id).await?;
        let mut csv = String::from(
            "id,payment_id,amount,currency,reason,status,funding_bucket,created_at,updated_at\n",
        );
        for refund in refunds {
            let cells = [
                refund.id,
                refund.payment_id,
                refund.amount.to_string(),
                refund.currency,
                refund.reason.unwrap_or_default(),
                refund.status,
                refund.funding_bucket,
                refund.created_at.to_rfc3339(),
                refund.updated_at.to_rfc3339(),
            ];
            csv.push_str(
                &cells
                    .iter()
                    .map(|cell| escape_csv_cell(cell))
                    .collect::<Vec<_>>()
                    .join(","),
            );
            csv.push('\n');
        }
        Ok(csv)
    }
}
