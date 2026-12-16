use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use validator::Validate;

pub const WEBHOOK_EVENT_TYPES: &[&str] = &[
    "payment.created",
    "payment.processing",
    "payment.authorized",
    "payment.succeeded",
    "payment.attempt_declined",
    "payment.canceled",
    "payment.expired",
    "refund.requested",
    "refund.succeeded",
    "refund.failed",
    "settlement.succeeded",
    "payout.requested",
    "payout.succeeded",
    "payout.failed",
];

#[derive(Deserialize, Validate)]
pub struct CreateWebhookEndpoint {
    #[validate(length(min = 1, max = 2048, message = "Webhook URL is required"))]
    pub url: String,
    #[validate(length(min = 1, message = "Choose at least one event type"))]
    pub event_types: Vec<String>,
}

#[derive(Deserialize)]
pub struct UpdateWebhookEndpoint {
    pub url: Option<String>,
    pub event_types: Option<Vec<String>>,
    pub enabled: Option<bool>,
}

#[derive(Serialize)]
pub struct WebhookEndpointDetails {
    pub id: String,
    pub merchant_id: String,
    pub url: String,
    pub event_types: Vec<String>,
    pub enabled: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: Option<DateTime<Utc>>,
}

#[derive(Serialize)]
pub struct WebhookEndpointSecret {
    #[serde(flatten)]
    pub endpoint: WebhookEndpointDetails,
    pub secret: String,
}

#[derive(Serialize)]
pub struct WebhookDeliveryDetails {
    pub id: String,
    pub endpoint_id: String,
    pub event_id: String,
    pub event_type: String,
    pub status: String,
    pub attempts: i32,
    pub last_status_code: Option<i32>,
    pub last_error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub delivered_at: Option<DateTime<Utc>>,
}

#[derive(Serialize)]
pub struct WebhookAttemptDetails {
    pub id: String,
    pub delivery_id: String,
    pub attempt_no: i32,
    pub outcome: String,
    pub status_code: Option<i32>,
    pub error: Option<String>,
    pub duration_ms: Option<i32>,
    pub created_at: DateTime<Utc>,
}
