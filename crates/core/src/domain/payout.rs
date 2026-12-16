use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use validator::Validate;

#[derive(Deserialize, Validate)]
pub struct CreatePayout {
    #[validate(range(
        min = 1,
        max = 1000000000,
        message = "Amount must be between 1 and 1000000000"
    ))]
    pub amount: i64,
}

#[derive(Serialize, Deserialize)]
pub struct PayoutDetails {
    pub id: String,
    pub merchant_id: String,
    pub amount: i64,
    pub currency: String,
    pub status: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}
