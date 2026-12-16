use chrono::{DateTime, Utc};
use fluxpay_core::domain::payment::{PaymentDetails, PaymentStatus};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
pub struct PaymentQuery {
    pub status: Option<PaymentStatus>,
    pub order_ref: Option<String>,
    pub created_from: Option<DateTime<Utc>>,
    pub created_before: Option<DateTime<Utc>>,
    pub cursor: Option<String>,
    pub limit: Option<u16>,
}

#[derive(Serialize)]
pub struct PaymentList {
    pub data: Vec<PaymentDetails>,
    pub next_cursor: Option<String>,
}
