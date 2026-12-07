use chrono::{DateTime, Utc};
use serde::Serialize;

#[derive(Serialize)]
pub struct ApiKey {
    pub id: String,
    pub merchant_id: String,
    pub prefix: String,
    pub scopes: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub revoked_at: Option<DateTime<Utc>>,
}

pub struct NewApiKey {
    pub id: String,
    pub prefix: String,
    pub key_hash: String,
    pub scopes: Vec<String>,
}
