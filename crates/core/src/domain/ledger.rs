use chrono::{DateTime, Utc};
use serde::Serialize;

#[derive(Serialize)]
pub struct BalanceSummary {
    pub merchant_id: String,
    pub currency: String,
    pub pending: i64,
    pub available: i64,
    pub refund_reserved: i64,
    pub payout_reserved: i64,
    pub as_of: DateTime<Utc>,
}

#[derive(Serialize)]
pub struct LedgerEntryView {
    pub id: String,
    pub journal_id: String,
    pub source_type: String,
    pub source_id: String,
    pub posting_kind: String,
    pub account_type: String,
    pub direction: String,
    pub amount: i64,
    pub currency: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Serialize)]
pub struct PaymentAttemptView {
    pub id: String,
    pub status: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Serialize)]
pub struct RefundTotals {
    pub reserved: i64,
    pub succeeded: i64,
    pub failed: i64,
}

#[derive(Serialize)]
pub struct SettlementSummary {
    pub settlement_state: String,
    pub gross_amount: i64,
    pub refunded_before_settlement: i64,
    pub settled_amount: i64,
    pub fee_amount: i64,
    pub net_amount: i64,
}
