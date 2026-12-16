use std::sync::Arc;

use axum::{Json, Router, extract::State, routing::get};
use fluxpay_core::domain::routing::{RoutingView, UpdateRouting};

use crate::{
    errors::ApiError,
    extractors::{
        payment_auth::{RoutingManager, RoutingReader},
        request::ReqJson,
    },
    state::AppState,
    utils::response::SuccessResponse,
};

pub fn build_routing_routes() -> Router<Arc<AppState>> {
    Router::new().route("/api/v1/routing", get(routing).put(update_routing))
}

async fn routing(
    State(state): State<Arc<AppState>>,
    RoutingReader(auth): RoutingReader,
) -> Result<Json<SuccessResponse<RoutingView>>, ApiError> {
    let view = state.routing_uc.get(&auth.merchant_id).await?;
    Ok(Json(SuccessResponse::new(view)))
}

async fn update_routing(
    State(state): State<Arc<AppState>>,
    RoutingManager(auth): RoutingManager,
    ReqJson(request): ReqJson<UpdateRouting>,
) -> Result<Json<SuccessResponse<RoutingView>>, ApiError> {
    let actor_id = auth.user_id.as_deref().or(auth.key_id.as_deref());
    let view = state
        .routing_uc
        .update(&auth.merchant_id, actor_id, &request)
        .await?;
    Ok(Json(SuccessResponse::new(view)))
}
