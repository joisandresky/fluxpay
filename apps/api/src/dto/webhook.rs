use serde::Deserialize;

#[derive(Deserialize)]
pub struct DeliveryQuery {
    pub endpoint_id: Option<String>,
    pub event_type: Option<String>,
}
