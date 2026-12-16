use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::get,
};
use fluxpay_core::domain::payout::{CreatePayout, PayoutDetails};

use crate::{
    dto::common::ListResponse,
    errors::ApiError,
    extractors::{
        payment_auth::{PayoutReader, PayoutWriter},
        request::ReqJson,
    },
    handlers::payment_handler::idempotency_key,
    state::AppState,
    utils::response::{SuccessResponse, csv_response},
};

pub fn build_payout_routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", get(list_payouts).post(create_payout))
        .route("/export", get(export_payouts))
        .route("/{id}", get(get_payout))
}

async fn create_payout(
    State(state): State<Arc<AppState>>,
    PayoutWriter(key): PayoutWriter,
    headers: HeaderMap,
    ReqJson(request): ReqJson<CreatePayout>,
) -> Result<impl IntoResponse, ApiError> {
    let idempotency_key = idempotency_key(&headers)?;
    let payout = state
        .payout_uc
        .create(&key.merchant_id, idempotency_key, request)
        .await?;
    Ok(SuccessResponse::new(payout).with_status(StatusCode::ACCEPTED))
}

async fn list_payouts(
    State(state): State<Arc<AppState>>,
    PayoutReader(key): PayoutReader,
) -> Result<Json<ListResponse<PayoutDetails>>, ApiError> {
    let payouts = state.payout_uc.list(&key.merchant_id).await?;
    Ok(Json(ListResponse::new(payouts)))
}

async fn export_payouts(
    State(state): State<Arc<AppState>>,
    PayoutReader(auth): PayoutReader,
) -> Result<axum::response::Response, ApiError> {
    let csv = state.payout_uc.export_csv(&auth.merchant_id).await?;
    Ok(csv_response(csv, "payouts.csv"))
}

async fn get_payout(
    State(state): State<Arc<AppState>>,
    PayoutReader(key): PayoutReader,
    Path(id): Path<String>,
) -> Result<SuccessResponse<PayoutDetails>, ApiError> {
    let payout = state.payout_uc.get(&key.merchant_id, &id).await?;
    Ok(SuccessResponse::new(payout))
}
