use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post},
};
use fluxpay_core::{
    application::errors::CoreUsecaseError,
    domain::ops::{ProviderFaultRequest, ReconciliationCase, ResolveReconciliation},
};

use crate::{
    dto::common::ListResponse,
    errors::ApiError,
    extractors::{operator::OperatorAuth, request::ReqJson},
    state::AppState,
    utils::response::SuccessResponse,
};

pub fn build_ops_routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/providers", get(list_providers))
        .route("/providers/{id}/faults", post(configure_fault))
        .route("/jobs", get(list_jobs))
        .route("/jobs/{id}/replay", post(replay_job))
        .route("/reconciliation", get(list_reconciliation))
        .route("/reconciliation/{id}/recheck", post(recheck_case))
        .route("/reconciliation/{id}/resolve", post(resolve_case))
        .route("/audit", get(list_audit))
}

async fn list_providers(
    State(state): State<Arc<AppState>>,
    _: OperatorAuth,
) -> Result<SuccessResponse<serde_json::Value>, ApiError> {
    Ok(SuccessResponse::new(state.ops_uc.list_providers().await?))
}

async fn configure_fault(
    State(state): State<Arc<AppState>>,
    auth: OperatorAuth,
    Path(provider_id): Path<String>,
    ReqJson(request): ReqJson<ProviderFaultRequest>,
) -> Result<(StatusCode, SuccessResponse<serde_json::Value>), ApiError> {
    auth.require_admin()?;
    let result = state
        .ops_uc
        .set_provider_fault(&provider_id, &request, &auth.actor)
        .await?;
    Ok((
        StatusCode::CREATED,
        SuccessResponse::new(result).with_status(StatusCode::CREATED),
    ))
}

async fn list_jobs(
    State(state): State<Arc<AppState>>,
    _: OperatorAuth,
) -> Result<SuccessResponse<serde_json::Value>, ApiError> {
    let provider_jobs = state.ops_uc.list_provider_jobs().await?;
    let jobs = state.ops_uc.list_durable_jobs().await?;
    Ok(SuccessResponse::new(serde_json::json!({
        "provider_jobs": provider_jobs,
        "jobs": jobs,
    })))
}

async fn replay_job(
    State(state): State<Arc<AppState>>,
    auth: OperatorAuth,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    auth.require_admin()?;
    match state.ops_uc.replay_provider_job(&id, &auth.actor).await {
        Ok(()) => return Ok(StatusCode::ACCEPTED),
        Err(CoreUsecaseError::NotFound) => {}
        Err(error) => return Err(error.into()),
    }
    state.ops_uc.replay_durable_job(&id, &auth.actor).await?;
    Ok(StatusCode::ACCEPTED)
}

async fn list_reconciliation(
    State(state): State<Arc<AppState>>,
    _: OperatorAuth,
) -> Result<Json<ListResponse<ReconciliationCase>>, ApiError> {
    let cases = state.ops_uc.list_cases().await?;
    Ok(Json(ListResponse::new(cases)))
}

async fn recheck_case(
    State(state): State<Arc<AppState>>,
    auth: OperatorAuth,
    Path(id): Path<String>,
) -> Result<SuccessResponse<ReconciliationCase>, ApiError> {
    auth.require_admin()?;
    let case = state.ops_uc.recheck_case(&id, &auth.actor).await?;
    Ok(SuccessResponse::new(case))
}

async fn resolve_case(
    State(state): State<Arc<AppState>>,
    auth: OperatorAuth,
    Path(id): Path<String>,
    ReqJson(request): ReqJson<ResolveReconciliation>,
) -> Result<SuccessResponse<ReconciliationCase>, ApiError> {
    auth.require_admin()?;
    let case = state
        .ops_uc
        .resolve_case(&id, &request.reason, &auth.actor)
        .await?;
    Ok(SuccessResponse::new(case))
}

async fn list_audit(
    State(state): State<Arc<AppState>>,
    _: OperatorAuth,
) -> Result<Json<ListResponse<fluxpay_core::domain::ops::AuditEventView>>, ApiError> {
    let events = state.ops_uc.list_audit().await?;
    Ok(Json(ListResponse::new(events)))
}
