use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use validator::Validate;

pub const INITIAL_PAYMENT_STATUS: &str = "REQUIRES_PAYMENT";
pub const INITIAL_PAYMENT_VERSION: i32 = 1;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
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
    pub fn from_db(value: &str) -> Option<Self> {
        [
            Self::RequiresPayment,
            Self::Processing,
            Self::Authorized,
            Self::Succeeded,
            Self::Canceled,
            Self::Expired,
        ]
        .into_iter()
        .find(|status| status.as_str() == value)
    }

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

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PaymentMethod {
    CardTest,
    VaTest,
    QrTest,
}

impl PaymentMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::CardTest => "CARD_TEST",
            Self::VaTest => "VA_TEST",
            Self::QrTest => "QR_TEST",
        }
    }
}

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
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

#[derive(Clone)]
pub struct PaymentCreationActor {
    pub merchant_id: String,
    pub api_key_id: Option<String>,
    pub user_id: Option<String>,
}

pub struct NewPaymentIntent {
    pub id: String,
    pub request: CreatePayment,
    pub expires_at: DateTime<Utc>,
    pub fee_bps: i32,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaymentAttemptStatus {
    Created,
    Submitted,
    Unknown,
    Authorized,
    Captured,
    Declined,
    Voided,
}

#[derive(Clone, Copy)]
pub enum PaymentClosure {
    Cancel,
    Expire,
}

impl PaymentClosure {
    pub fn status(self) -> PaymentStatus {
        match self {
            Self::Cancel => PaymentStatus::Canceled,
            Self::Expire => PaymentStatus::Expired,
        }
    }
}

impl PaymentAttemptStatus {
    pub fn from_db(value: &str) -> Option<Self> {
        [
            Self::Created,
            Self::Submitted,
            Self::Unknown,
            Self::Authorized,
            Self::Captured,
            Self::Declined,
            Self::Voided,
        ]
        .into_iter()
        .find(|status| status.as_str() == value)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "CREATED",
            Self::Submitted => "SUBMITTED",
            Self::Unknown => "UNKNOWN",
            Self::Authorized => "AUTHORIZED",
            Self::Captured => "CAPTURED",
            Self::Declined => "DECLINED",
            Self::Voided => "VOIDED",
        }
    }

    // The caller must verify provider outcomes before applying them.
    pub fn transition(
        self,
        intent: PaymentStatus,
        next: Self,
        closure: Option<PaymentClosure>,
    ) -> Option<PaymentStatus> {
        use PaymentAttemptStatus::*;

        if self == next {
            return Some(intent);
        }

        let safe_to_close =
            || closure.map_or(PaymentStatus::RequiresPayment, PaymentClosure::status);

        match (intent, self, next) {
            (PaymentStatus::Authorized, Authorized, Submitted) => Some(PaymentStatus::Processing),
            (PaymentStatus::Processing, Created, Submitted)
            | (PaymentStatus::Processing, Created | Submitted, Unknown) => Some(intent),
            (PaymentStatus::Processing, Created | Submitted | Unknown, Authorized) => {
                Some(PaymentStatus::Authorized)
            }
            (PaymentStatus::Processing, Created | Submitted | Unknown, Captured)
            | (PaymentStatus::Authorized, Authorized, Captured) => Some(PaymentStatus::Succeeded),
            (PaymentStatus::Processing, Created | Submitted | Unknown, Declined)
            | (PaymentStatus::Authorized, Authorized, Voided)
            | (PaymentStatus::Processing, Submitted | Unknown, Voided) => Some(safe_to_close()),
            _ => None,
        }
    }
}

#[derive(Serialize)]
pub struct PaymentDetail {
    #[serde(flatten)]
    pub payment: PaymentDetails,
    pub attempts: Vec<crate::domain::ledger::PaymentAttemptView>,
    pub refund_totals: crate::domain::ledger::RefundTotals,
    pub refundable_amount: i64,
    pub settlement_summary: Option<crate::domain::ledger::SettlementSummary>,
}
