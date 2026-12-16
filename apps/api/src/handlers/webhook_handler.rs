use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, Query, State, rejection::QueryRejection},
    http::{StatusCode, header},
    response::IntoResponse,
    routing::{get, patch, post},
};
use fluxpay_core::domain::webhook::{
    CreateWebhookEndpoint, UpdateWebhookEndpoint, WebhookDeliveryDetails, WebhookEndpointDetails,
};

use crate::{
    dto::{common::ListResponse, webhook::DeliveryQuery},
    errors::ApiError,
    extractors::{payment_auth::WebhookManager, request::ReqJson},
    state::AppState,
    utils::response::SuccessResponse,
};

pub fn build_webhook_routes() -> Router<Arc<AppState>> {
    Router::new()
        .route(
            "/api/v1/webhook-endpoints",
            get(list_endpoints).post(create_endpoint),
        )
        .route(
            "/api/v1/webhook-endpoints/{id}",
            patch(update_endpoint).delete(delete_endpoint),
        )
        .route(
            "/api/v1/webhook-endpoints/{id}/rotate-secret",
            post(rotate_secret),
        )
        .route(
            "/api/v1/webhook-endpoints/{id}/test",
            post(send_test_delivery),
        )
        .route("/api/v1/webhook-deliveries", get(list_deliveries))
        .route("/api/v1/webhook-deliveries/{id}", get(get_delivery))
        .route(
            "/api/v1/webhook-deliveries/{id}/replay",
            post(replay_delivery),
        )
}

async fn list_endpoints(
    State(state): State<Arc<AppState>>,
    WebhookManager(key): WebhookManager,
) -> Result<Json<ListResponse<WebhookEndpointDetails>>, ApiError> {
    let endpoints = state.webhook_uc.list_endpoints(&key.merchant_id).await?;
    Ok(Json(ListResponse::new(endpoints)))
}

async fn create_endpoint(
    State(state): State<Arc<AppState>>,
    WebhookManager(key): WebhookManager,
    ReqJson(request): ReqJson<CreateWebhookEndpoint>,
) -> Result<impl IntoResponse, ApiError> {
    let created = state
        .webhook_uc
        .create_endpoint(&key.merchant_id, request)
        .await?;
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        SuccessResponse::new(created).with_status(StatusCode::CREATED),
    ))
}

async fn update_endpoint(
    State(state): State<Arc<AppState>>,
    WebhookManager(key): WebhookManager,
    Path(id): Path<String>,
    ReqJson(request): ReqJson<UpdateWebhookEndpoint>,
) -> Result<SuccessResponse<WebhookEndpointDetails>, ApiError> {
    let updated = state
        .webhook_uc
        .update_endpoint(&key.merchant_id, &id, request)
        .await?;
    Ok(SuccessResponse::new(updated))
}

async fn delete_endpoint(
    State(state): State<Arc<AppState>>,
    WebhookManager(key): WebhookManager,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    state
        .webhook_uc
        .delete_endpoint(&key.merchant_id, &id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn rotate_secret(
    State(state): State<Arc<AppState>>,
    WebhookManager(key): WebhookManager,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let rotated = state
        .webhook_uc
        .rotate_secret(&key.merchant_id, &id)
        .await?;
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        SuccessResponse::new(rotated),
    ))
}

async fn send_test_delivery(
    State(state): State<Arc<AppState>>,
    WebhookManager(auth): WebhookManager,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let actor_id = auth.user_id.as_deref().or(auth.key_id.as_deref());
    let delivery = state
        .webhook_uc
        .send_test_delivery(&auth.merchant_id, &id, actor_id)
        .await?;
    Ok((StatusCode::ACCEPTED, SuccessResponse::new(delivery)))
}

async fn list_deliveries(
    State(state): State<Arc<AppState>>,
    WebhookManager(key): WebhookManager,
    query: Result<Query<DeliveryQuery>, QueryRejection>,
) -> Result<Json<ListResponse<WebhookDeliveryDetails>>, ApiError> {
    let Query(query) = query.map_err(|_| ApiError::InvalidQuery)?;
    let deliveries = state
        .webhook_uc
        .list_deliveries(
            &key.merchant_id,
            query.endpoint_id.as_deref(),
            query.event_type.as_deref(),
        )
        .await?;
    Ok(Json(ListResponse::new(deliveries)))
}

async fn get_delivery(
    State(state): State<Arc<AppState>>,
    WebhookManager(key): WebhookManager,
    Path(id): Path<String>,
) -> Result<SuccessResponse<serde_json::Value>, ApiError> {
    let (delivery, attempts) = state.webhook_uc.get_delivery(&key.merchant_id, &id).await?;
    Ok(SuccessResponse::new(serde_json::json!({
        "delivery": delivery,
        "attempts": attempts,
    })))
}

async fn replay_delivery(
    State(state): State<Arc<AppState>>,
    WebhookManager(key): WebhookManager,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let delivery = state
        .webhook_uc
        .replay_delivery(&key.merchant_id, &id)
        .await?;
    Ok(SuccessResponse::new(delivery).with_status(StatusCode::ACCEPTED))
}
