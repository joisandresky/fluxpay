use std::sync::Arc;

use axum::{Router, extract::State, http::StatusCode, routing::post};
use fluxpay_core::domain::user::{CreateUser, UserResponse};

use crate::{
    errors::ApiError, extractors::request::ReqJson, state::AppState,
    utils::response::SuccessResponse,
};

pub fn build_user_routes() -> Router<Arc<AppState>> {
    Router::new().route("/register", post(register_user))
}

async fn register_user(
    State(app_state): State<Arc<AppState>>,
    ReqJson(req): ReqJson<CreateUser>,
) -> Result<SuccessResponse<UserResponse>, ApiError> {
    let resp = app_state.user_uc.register_user(req).await?;

    Ok(SuccessResponse::new(resp).with_status(StatusCode::CREATED))
}
