use std::sync::Arc;

use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::post,
};
use fluxpay_core::application::{errors::CoreUsecaseError, ports::provider_inbox::InboxAcceptance};

use crate::{errors::ApiError, state::AppState};

pub fn build_provider_webhook_routes() -> Router<Arc<AppState>> {
    Router::new().route("/api/v1/provider-webhooks/{provider}", post(receive))
}

async fn receive(
    State(state): State<Arc<AppState>>,
    Path(provider): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<(StatusCode, Json<serde_json::Value>), ApiError> {
    let headers: Vec<(String, String)> = headers
        .iter()
        .filter_map(|(name, value)| {
            value
                .to_str()
                .ok()
                .map(|value| (name.as_str().to_owned(), value.to_owned()))
        })
        .collect();
    let outcome = state
        .inbox_uc
        .ingest(&provider, &headers, body.to_vec())
        .await
        .map_err(CoreUsecaseError::RepositoryError)?;
    let (status, payload) = match outcome {
        InboxAcceptance::Accepted => (StatusCode::ACCEPTED, serde_json::json!({"accepted": true})),
        InboxAcceptance::Duplicate => (
            StatusCode::OK,
            serde_json::json!({"accepted": true, "duplicate": true}),
        ),
        InboxAcceptance::Quarantined => (
            StatusCode::ACCEPTED,
            serde_json::json!({"accepted": true, "quarantined": true}),
        ),
    };
    Ok((status, Json(payload)))
}
