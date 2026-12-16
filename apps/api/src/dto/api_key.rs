use fluxpay_core::domain::api_key::ApiKey;
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
pub struct MerchantQuery {
    pub merchant_id: String,
}

#[derive(Deserialize)]
pub struct CreateApiKey {
    pub scopes: Vec<String>,
}

#[derive(Serialize)]
pub struct CreatedApiKey {
    #[serde(flatten)]
    pub key: ApiKey,
    pub token: String,
}
