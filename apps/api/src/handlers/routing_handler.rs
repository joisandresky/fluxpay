use std::sync::Arc;

use axum::{Json, Router, extract::State, routing::get};

use crate::{
    errors::ApiError, extractors::payment_auth::RoutingReader, state::AppState,
    utils::response::SuccessResponse,
};

pub fn build_routing_routes() -> Router<Arc<AppState>> {
    Router::new().route("/api/v1/routing", get(routing))
}

async fn routing(
    State(state): State<Arc<AppState>>,
    RoutingReader(_auth): RoutingReader,
) -> Result<Json<SuccessResponse<serde_json::Value>>, ApiError> {
    let providers = state
        .provider_routing
        .provider_descriptors()
        .into_iter()
        .map(|provider| {
            serde_json::json!({
                "id": provider.id,
                "enabled": provider.enabled,
                "priority": provider.priority,
                "capabilities": provider.capabilities,
            })
        })
        .collect::<Vec<_>>();
    Ok(Json(SuccessResponse::new(serde_json::json!({
        "version": state.provider_routing.config_version(),
        "selection": "lowest_priority_then_provider_id",
        "providers": providers,
    }))))
}
