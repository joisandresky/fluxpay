use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub(crate) enum OperationType {
    Charge,
    Authorize,
    Capture,
    Void,
    Refund,
    Settle,
    Payout,
}

impl OperationType {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Charge => "CHARGE",
            Self::Authorize => "AUTHORIZE",
            Self::Capture => "CAPTURE",
            Self::Void => "VOID",
            Self::Refund => "REFUND",
            Self::Settle => "SETTLE",
            Self::Payout => "PAYOUT",
        }
    }

    pub(crate) fn requires_authorization(self) -> bool {
        matches!(self, Self::Capture | Self::Void)
    }

    pub(crate) fn requires_related_ref(self) -> bool {
        matches!(self, Self::Refund)
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub(crate) enum Method {
    CardTest,
    VaTest,
    QrTest,
}

impl Method {
    pub(crate) fn as_str(&self) -> &'static str {
        match self {
            Self::CardTest => "CARD_TEST",
            Self::VaTest => "VA_TEST",
            Self::QrTest => "QR_TEST",
        }
    }
}

#[derive(Deserialize, Serialize)]
pub(crate) enum Currency {
    #[serde(rename = "IDR")]
    Idr,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OperationRequest {
    pub(crate) operation_id: String,
    #[serde(rename = "type")]
    pub(crate) operation_type: OperationType,
    pub(crate) merchant_ref: String,
    pub(crate) amount: i64,
    pub(crate) currency: Currency,
    pub(crate) method: Method,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) authorization_ref: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) related_ref: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct Operation {
    pub(crate) operation_id: String,
    #[serde(rename = "type")]
    pub(crate) operation_type: String,
    pub(crate) merchant_ref: String,
    pub(crate) amount: i64,
    pub(crate) currency: Currency,
    pub(crate) method: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) authorization_ref: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) related_ref: Option<String>,
    pub(crate) provider_ref: String,
    pub(crate) status: String,
    pub(crate) version: i32,
}

#[derive(Serialize)]
pub(crate) struct ReportOperation {
    pub(crate) operation_id: String,
    #[serde(rename = "type")]
    pub(crate) operation_type: String,
    pub(crate) status: String,
    pub(crate) provider_ref: String,
    pub(crate) merchant_ref: String,
    pub(crate) amount: i64,
    pub(crate) currency: Currency,
    pub(crate) method: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) authorization_ref: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) related_ref: Option<String>,
    pub(crate) version: i32,
    pub(crate) created_at: DateTime<Utc>,
}

#[derive(Deserialize)]
pub(crate) struct ReportQuery {
    pub(crate) cursor: Option<String>,
    pub(crate) limit: Option<u16>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct ReportCursor {
    pub(crate) created_at: DateTime<Utc>,
    pub(crate) operation_id: String,
}

#[derive(Serialize)]
pub(crate) struct ReportPage {
    pub(crate) data: Vec<ReportOperation>,
    pub(crate) next_cursor: Option<String>,
    pub(crate) as_of: DateTime<Utc>,
    pub(crate) totals: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
pub(crate) struct FaultRequest {
    pub(crate) scenario: String,
    pub(crate) operation_id: Option<String>,
    pub(crate) count: Option<i32>,
    pub(crate) delay_ms: Option<i32>,
}
