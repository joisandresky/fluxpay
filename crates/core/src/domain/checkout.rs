use serde::Serialize;

#[derive(Serialize)]
pub struct CheckoutInfo {
    #[serde(skip)]
    pub merchant_id: String,
    pub order_ref: String,
    pub amount: i64,
    pub currency: String,
    pub capture_mode: String,
    pub status: String,
    pub expires_at: chrono::DateTime<chrono::Utc>,
    pub method: Option<String>,
    pub reference: Option<String>,
}

#[derive(Serialize)]
pub struct CheckoutAcceptance {
    pub attempt_id: String,
    pub status: &'static str,
}

#[derive(Serialize)]
pub struct CheckoutContext {
    #[serde(flatten)]
    pub checkout: CheckoutInfo,
    pub methods: Vec<crate::domain::payment::PaymentMethod>,
}
