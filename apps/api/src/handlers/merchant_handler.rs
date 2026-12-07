use std::sync::Arc;

use axum::{
    Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, get, post},
};
use fluxpay_core::domain::merchant::{
    AddMember, CreateMerchant, Merchant, MerchantMember, MerchantResponse,
};

use crate::{
    errors::ApiError,
    extractors::{auth::AuthenticatedSession, request::ReqJson, trusted_origin::TrustedOrigin},
    state::AppState,
    utils::response::SuccessResponse,
};

pub fn build_merchant_routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", post(create_merchant))
        .route("/{id}", get(get_merchant_by_id))
        .route(
            "/{id}/members",
            get(get_members_by_merchant_id).post(add_member),
        )
        .route("/{id}/members/{user_id}", delete(remove_member))
}

async fn create_merchant(
    State(app_state): State<Arc<AppState>>,
    AuthenticatedSession { user, .. }: AuthenticatedSession,
    _: TrustedOrigin,
    ReqJson(req): ReqJson<CreateMerchant>,
) -> Result<SuccessResponse<MerchantResponse>, ApiError> {
    let merchant = app_state
        .merchant_uc
        .create_with_owner(&user.id, req)
        .await?;

    Ok(SuccessResponse::new(merchant.into()).with_status(StatusCode::CREATED))
}

async fn get_merchant_by_id(
    State(app_state): State<Arc<AppState>>,
    AuthenticatedSession { user, .. }: AuthenticatedSession,
    Path(id): Path<String>,
) -> Result<SuccessResponse<Merchant>, ApiError> {
    let merchant = app_state
        .merchant_uc
        .get_merchant_by_id(&id, &user.id)
        .await?;

    Ok(SuccessResponse::new(merchant))
}

async fn get_members_by_merchant_id(
    State(app_state): State<Arc<AppState>>,
    AuthenticatedSession { user, .. }: AuthenticatedSession,
    Path(id): Path<String>,
) -> Result<SuccessResponse<Vec<MerchantMember>>, ApiError> {
    let members = app_state
        .merchant_uc
        .get_members_by_merchant_id(&id, &user.id)
        .await?;

    Ok(SuccessResponse::new(members))
}

async fn add_member(
    State(app_state): State<Arc<AppState>>,
    AuthenticatedSession { user, .. }: AuthenticatedSession,
    _: TrustedOrigin,
    Path(id): Path<String>,
    ReqJson(req): ReqJson<AddMember>,
) -> Result<SuccessResponse<MerchantMember>, ApiError> {
    let member = app_state
        .merchant_uc
        .add_merchant_member(&user.id, &id, req)
        .await?;

    Ok(SuccessResponse::new(member).with_status(StatusCode::CREATED))
}

async fn remove_member(
    State(app_state): State<Arc<AppState>>,
    AuthenticatedSession { user, .. }: AuthenticatedSession,
    _: TrustedOrigin,
    Path((merchant_id, member_user_id)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    app_state
        .merchant_uc
        .remove_merchant_member(&user.id, &merchant_id, &member_user_id)
        .await?;

    Ok(StatusCode::NO_CONTENT)
}
