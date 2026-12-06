use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{
    domain::{merchant::MerchantInfo, user::UserResponse},
    utils::constants::SESSION_COOKIE_MAX_AGE,
};

#[derive(Clone, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub user_id: String,
    pub token_hash: String,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub revoked_at: Option<DateTime<Utc>>,
}

impl Session {
    pub fn new(user_id: &str, token_hash: &str) -> Self {
        let now = Utc::now();
        let expires_at = now + chrono::Duration::seconds(SESSION_COOKIE_MAX_AGE as i64); // Set expiration to 24 hours from now

        Self {
            id: ulid::Ulid::generate().to_string(),
            user_id: user_id.to_string(),
            token_hash: token_hash.to_string(),
            created_at: now,
            expires_at,
            revoked_at: None,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct MeResponse {
    #[serde(flatten)]
    pub user_response: UserResponse,
    pub memberships: Vec<MerchantInfo>,
}
