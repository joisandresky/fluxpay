use serde::{Deserialize, Serialize};
use validator::Validate;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MerchantRole {
    Owner,
    Viewer,
}

impl MerchantRole {
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Viewer => "viewer",
        }
    }
}

impl std::fmt::Display for MerchantRole {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Merchant {
    pub id: String,
    pub name: String,
    pub email: String,
    pub address: Option<String>,
    pub phone_number: Option<String>,
    pub website: Option<String>,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: Option<chrono::DateTime<chrono::Utc>>,
    pub deleted_at: Option<chrono::DateTime<chrono::Utc>>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct MerchantInfo {
    pub merchant_id: String,
    pub merchant_name: String,
    pub role: String,
}

impl From<CreateMerchant> for Merchant {
    fn from(req: CreateMerchant) -> Self {
        Self {
            id: ulid::Ulid::generate().to_string(),
            name: req.name,
            email: req.email,
            address: req.address,
            phone_number: req.phone_number,
            website: req.website,
            created_at: chrono::Utc::now(),
            updated_at: None,
            deleted_at: None,
        }
    }
}

#[derive(Clone, Validate, Deserialize)]
pub struct CreateMerchant {
    #[validate(length(min = 1, message = "Merchant name cannot be empty"))]
    pub name: String,
    #[validate(email(message = "Invalid email format"))]
    pub email: String,
    pub address: Option<String>,
    #[validate(length(max = 50, message = "Phone number cannot exceed 50 characters"))]
    pub phone_number: Option<String>,
    pub website: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct MerchantResponse {
    pub id: String,
    pub name: String,
    pub email: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone_number: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub website: Option<String>,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

impl From<Merchant> for MerchantResponse {
    fn from(merchant: Merchant) -> Self {
        Self {
            id: merchant.id,
            name: merchant.name,
            email: merchant.email,
            address: merchant.address,
            phone_number: merchant.phone_number,
            website: merchant.website,
            created_at: merchant.created_at,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct MerchantMember {
    pub user_id: String,
    pub email: String,
    pub role: String,
}

#[derive(Clone, Validate, Deserialize)]
pub struct AddMember {
    #[validate(email(message = "Invalid email format"))]
    pub email: String,
}
