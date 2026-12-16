use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
pub struct RoutingRuleInput {
    pub provider_id: String,
    pub enabled: bool,
    pub priority: u32,
}

#[derive(Clone, Deserialize)]
pub struct UpdateRouting {
    pub version: u32,
    pub rules: Vec<RoutingRuleInput>,
}

#[derive(Clone, Serialize)]
pub struct RoutingProvider {
    pub id: String,
    pub enabled: bool,
    pub priority: u32,
    pub capabilities: Vec<serde_json::Value>,
    pub overridden: bool,
}

#[derive(Clone, Serialize)]
pub struct RoutingView {
    pub version: u32,
    pub source: String,
    pub selection: String,
    pub providers: Vec<RoutingProvider>,
}
