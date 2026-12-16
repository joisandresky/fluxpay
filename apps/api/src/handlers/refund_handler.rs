use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, Query, State, rejection::QueryRejection},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::get,
};
use fluxpay_core::domain::refund::{CreateRefund, RefundDetails};
use serde::Deserialize;

use crate::{
    dto::common::ListResponse,
    errors::ApiError,
    extractors::{
        payment_auth::{RefundReader, RefundWriter},
        request::ReqJson,
    },
    handlers::payment_handler::idempotency_key,
    state::AppState,
    utils::response::{SuccessResponse, csv_response},
};

pub fn build_refund_routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", get(list_refunds))
        .route("/export", get(export_refunds))
        .route("/{id}", get(get_refund))
}

pub async fn create_refund(
    State(state): State<Arc<AppState>>,
    RefundWriter(key): RefundWriter,
    Path(payment_id): Path<String>,
    headers: HeaderMap,
    ReqJson(request): ReqJson<CreateRefund>,
) -> Result<impl IntoResponse, ApiError> {
    let idempotency_key = idempotency_key(&headers)?;
    let refund = state
        .refund_uc
        .create(&key.merchant_id, idempotency_key, &payment_id, request)
        .await?;
    Ok(SuccessResponse::new(refund).with_status(StatusCode::ACCEPTED))
}

#[derive(Deserialize)]
struct RefundQuery {
    payment_id: Option<String>,
}

async fn list_refunds(
    State(state): State<Arc<AppState>>,
    RefundReader(key): RefundReader,
    query: Result<Query<RefundQuery>, QueryRejection>,
) -> Result<Json<ListResponse<RefundDetails>>, ApiError> {
    let Query(query) = query.map_err(|_| ApiError::InvalidQuery)?;
    let refunds = state
        .refund_uc
        .list(&key.merchant_id, query.payment_id.as_deref())
        .await?;
    Ok(Json(ListResponse::new(refunds)))
}

async fn export_refunds(
    State(state): State<Arc<AppState>>,
    RefundReader(auth): RefundReader,
    query: Result<Query<RefundQuery>, QueryRejection>,
) -> Result<axum::response::Response, ApiError> {
    let Query(query) = query.map_err(|_| ApiError::InvalidQuery)?;
    let csv = state
        .refund_uc
        .export_csv(&auth.merchant_id, query.payment_id.as_deref())
        .await?;
    Ok(csv_response(csv, "refunds.csv"))
}

async fn get_refund(
    State(state): State<Arc<AppState>>,
    RefundReader(key): RefundReader,
    Path(id): Path<String>,
) -> Result<SuccessResponse<RefundDetails>, ApiError> {
    let refund = state.refund_uc.get(&key.merchant_id, &id).await?;
    Ok(SuccessResponse::new(refund))
}
