use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use validator::Validate;

pub const INITIAL_PAYMENT_STATUS: &str = "REQUIRES_PAYMENT";
pub const INITIAL_PAYMENT_VERSION: i32 = 1;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PaymentStatus {
    RequiresPayment,
    Processing,
    Authorized,
    Succeeded,
    Canceled,
    Expired,
}

impl PaymentStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RequiresPayment => INITIAL_PAYMENT_STATUS,
            Self::Processing => "PROCESSING",
            Self::Authorized => "AUTHORIZED",
            Self::Succeeded => "SUCCEEDED",
            Self::Canceled => "CANCELED",
            Self::Expired => "EXPIRED",
        }
    }
}

#[derive(Serialize)]
pub struct PaymentDetails {
    pub id: String,
    pub order_ref: String,
    pub amount: i64,
    pub currency: String,
    pub capture_mode: String,
    pub description: Option<String>,
    pub status: String,
    pub version: i32,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

#[derive(Serialize, Deserialize)]
pub struct PaymentCursor {
    pub created_at: DateTime<Utc>,
    pub id: String,
}

pub struct PaymentFilters {
    pub status: Option<PaymentStatus>,
    pub order_ref: Option<String>,
    pub created_from: Option<DateTime<Utc>>,
    pub created_before: Option<DateTime<Utc>>,
    pub cursor: Option<PaymentCursor>,
    pub limit: u16,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
pub enum Currency {
    #[serde(rename = "IDR")]
    Idr,
}

impl Currency {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idr => "IDR",
        }
    }
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CaptureMode {
    Automatic,
    Manual,
}

impl CaptureMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Automatic => "AUTOMATIC",
            Self::Manual => "MANUAL",
        }
    }
}

#[derive(Deserialize, Serialize, Validate)]
pub struct CreatePayment {
    #[validate(length(min = 1, message = "Order reference is required"))]
    pub order_ref: String,
    #[validate(range(
        min = 1,
        max = 1000000000,
        message = "Amount must be between 1 and 1000000000"
    ))]
    pub amount: i64,
    pub currency: Currency,
    pub capture_mode: CaptureMode,
    pub description: Option<String>,
}

pub struct NewPaymentIntent {
    pub id: String,
    pub request: CreatePayment,
    pub expires_at: DateTime<Utc>,
}

#[derive(Deserialize, Serialize)]
pub struct PaymentCreated {
    pub id: String,
    pub order_ref: String,
    pub amount: i64,
    pub currency: Currency,
    pub capture_mode: CaptureMode,
    pub status: String,
    pub checkout_url: String,
    pub expires_at: DateTime<Utc>,
    pub version: i32,
}
