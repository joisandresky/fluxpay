use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use validator::Validate;

#[derive(Deserialize, Validate)]
pub struct CreateRefund {
    #[validate(range(
        min = 1,
        max = 1000000000,
        message = "Amount must be between 1 and 1000000000"
    ))]
    pub amount: i64,
    #[validate(length(max = 255, message = "Reason is too long"))]
    pub reason: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub struct RefundDetails {
    pub id: String,
    pub payment_id: String,
    pub merchant_id: String,
    pub amount: i64,
    pub currency: String,
    pub reason: Option<String>,
    pub status: String,
    pub funding_bucket: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}
