use chrono::{DateTime, Utc};
use serde::Serialize;

#[derive(Serialize)]
pub struct SettlementItemDetails {
    pub capture_id: String,
    pub gross_amount: i64,
    pub refunded_before_settlement: i64,
    pub eligible_amount: i64,
    pub fee_amount: i64,
    pub net_amount: i64,
}

#[derive(Serialize)]
pub struct SettlementDetails {
    pub id: String,
    pub merchant_id: String,
    pub provider_id: String,
    pub currency: String,
    pub eligible_amount: i64,
    pub fee_bps: i32,
    pub fee_amount: i64,
    pub net_amount: i64,
    pub status: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<SettlementItemDetails>,
}
