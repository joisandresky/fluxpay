use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Serialize)]
pub struct ReconciliationCase {
    pub id: String,
    pub case_key: String,
    pub case_type: String,
    pub severity: String,
    pub provider_id: Option<String>,
    pub merchant_id: Option<String>,
    pub entity_type: Option<String>,
    pub entity_id: Option<String>,
    pub status: String,
    pub evidence: serde_json::Value,
    pub resolution_reason: Option<String>,
    pub resolved_by: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub last_checked_at: Option<DateTime<Utc>>,
    pub resolved_at: Option<DateTime<Utc>>,
}

#[derive(Serialize)]
pub struct AuditEventView {
    pub id: String,
    pub actor_type: String,
    pub actor_id: Option<String>,
    pub action: String,
    pub resource_type: Option<String>,
    pub resource_id: Option<String>,
    pub reason: Option<String>,
    pub metadata: serde_json::Value,
    pub created_at: DateTime<Utc>,
}

#[derive(Deserialize)]
pub struct ResolveReconciliation {
    pub reason: String,
}

#[derive(Deserialize)]
pub struct ProviderFaultRequest {
    pub scenario: String,
    pub operation_id: Option<String>,
    pub count: Option<i32>,
    pub delay_ms: Option<i32>,
}

#[derive(Serialize)]
pub struct ProviderJobView {
    pub operation_id: String,
    pub provider_id: String,
    pub operation_type: Option<String>,
    pub operation_status: String,
    pub state: String,
    pub attempts: i32,
    pub available_at: DateTime<Utc>,
    pub lease_until: Option<DateTime<Utc>>,
}

#[derive(Serialize)]
pub struct DurableJobView {
    pub id: String,
    pub kind: String,
    pub logical_id: String,
    pub state: String,
    pub attempts: i32,
    pub available_at: DateTime<Utc>,
    pub lease_until: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
}
