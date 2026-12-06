use std::sync::Arc;

use axum::{Router, extract::State, http::StatusCode, routing::post};
use fluxpay_core::domain::merchant::{CreateMerchant, MerchantResponse};

use crate::{errors::ApiError, extractors::{auth::AuthenticatedSession, request::ReqJson, trusted_origin::TrustedOrigin}, state::AppState, utils::response::SuccessResponse};


pub fn build_merchant_routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", post(create_merchant))
}

async fn create_merchant(
    State(app_state): State<Arc<AppState>>,
    AuthenticatedSession{ user, ..}: AuthenticatedSession,
    _: TrustedOrigin,
    ReqJson(req): ReqJson<CreateMerchant>,
) -> Result<SuccessResponse<MerchantResponse>, ApiError> {
    let merchant = app_state.merchant_uc.create_with_owner(&user.id, req).await?;

    Ok(SuccessResponse::new(merchant.into()).with_status(StatusCode::CREATED))
}
