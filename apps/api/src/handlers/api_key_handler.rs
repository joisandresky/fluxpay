use std::sync::Arc;

use axum::{
    Router,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::IntoResponse,
    routing::{delete, get},
};
use fluxpay_core::domain::api_key::ApiKey;
use serde::{Deserialize, Serialize};

use crate::{
    errors::ApiError,
    extractors::{auth::AuthenticatedSession, request::ReqJson, trusted_origin::TrustedOrigin},
    state::AppState,
    utils::response::SuccessResponse,
};

#[derive(Deserialize)]
struct MerchantQuery {
    merchant_id: String,
}

#[derive(Deserialize)]
struct CreateApiKey {
    scopes: Vec<String>,
}

#[derive(Serialize)]
struct CreatedApiKey {
    #[serde(flatten)]
    key: ApiKey,
    token: String,
}

pub fn build_api_key_routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", get(list_keys).post(create_key))
        .route("/{id}", delete(revoke_key))
}

async fn list_keys(
    State(state): State<Arc<AppState>>,
    AuthenticatedSession { user, .. }: AuthenticatedSession,
    query: Result<Query<MerchantQuery>, axum::extract::rejection::QueryRejection>,
) -> Result<SuccessResponse<Vec<ApiKey>>, ApiError> {
    let Query(query) = query.map_err(|_| ApiError::InvalidMerchantQuery)?;

    let keys = state.api_key_uc.list(&query.merchant_id, &user.id).await?;
    Ok(SuccessResponse::new(keys))
}

async fn create_key(
    State(state): State<Arc<AppState>>,
    AuthenticatedSession { user, .. }: AuthenticatedSession,
    _: TrustedOrigin,
    query: Result<Query<MerchantQuery>, axum::extract::rejection::QueryRejection>,
    ReqJson(request): ReqJson<CreateApiKey>,
) -> Result<impl IntoResponse, ApiError> {
    let Query(query) = query.map_err(|_| ApiError::InvalidMerchantQuery)?;

    let (key, token) = state
        .api_key_uc
        .create(&query.merchant_id, &user.id, request.scopes)
        .await?;

    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        SuccessResponse::new(CreatedApiKey { key, token }).with_status(StatusCode::CREATED),
    ))
}

async fn revoke_key(
    State(state): State<Arc<AppState>>,
    AuthenticatedSession { user, .. }: AuthenticatedSession,
    _: TrustedOrigin,
    Path(id): Path<String>,
    query: Result<Query<MerchantQuery>, axum::extract::rejection::QueryRejection>,
) -> Result<StatusCode, ApiError> {
    let Query(query) = query.map_err(|_| ApiError::InvalidMerchantQuery)?;

    state
        .api_key_uc
        .revoke(&query.merchant_id, &user.id, &id)
        .await?;

    Ok(StatusCode::NO_CONTENT)
}
