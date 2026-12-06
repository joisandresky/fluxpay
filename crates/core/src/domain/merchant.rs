use serde::{Deserialize, Serialize};


#[derive(Clone, Serialize, Deserialize)]
pub struct MerchantInfo {
    pub merchant_id: String,
    pub merchant_name: String,
    pub role: String,
}
