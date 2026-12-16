use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Query, State, rejection::QueryRejection},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use fluxpay_core::domain::ledger::{BalanceSummary, LedgerEntryView};

use crate::{
    dto::{common::ListResponse, ledger::LedgerQuery},
    errors::ApiError,
    extractors::payment_auth::BalanceReader,
    state::AppState,
    utils::response::SuccessResponse,
};

pub fn build_ledger_routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/v1/balances", get(balances))
        .route("/api/v1/ledger", get(ledger))
        .route("/api/v1/ledger/export", get(ledger_export))
}

fn validate_range(
    from: Option<chrono::DateTime<chrono::Utc>>,
    before: Option<chrono::DateTime<chrono::Utc>>,
) -> Result<(), ApiError> {
    if from
        .zip(before)
        .is_some_and(|(from, before)| from >= before)
    {
        return Err(ApiError::InvalidQuery);
    }
    Ok(())
}

async fn balances(
    State(state): State<Arc<AppState>>,
    BalanceReader(key): BalanceReader,
) -> Result<SuccessResponse<BalanceSummary>, ApiError> {
    let summary = state.ledger_uc.balances(&key.merchant_id).await?;
    Ok(SuccessResponse::new(summary))
}

async fn ledger(
    State(state): State<Arc<AppState>>,
    BalanceReader(key): BalanceReader,
    query: Result<Query<LedgerQuery>, QueryRejection>,
) -> Result<Json<ListResponse<LedgerEntryView>>, ApiError> {
    let Query(query) = query.map_err(|_| ApiError::InvalidQuery)?;
    validate_range(query.from, query.before)?;
    let limit = i64::from(query.limit.unwrap_or(100));
    if !(1..=1000).contains(&limit) {
        return Err(ApiError::InvalidQuery);
    }
    let entries = state
        .ledger_uc
        .entries(&key.merchant_id, query.from, query.before, limit)
        .await?;
    Ok(Json(ListResponse::new(entries)))
}

async fn ledger_export(
    State(state): State<Arc<AppState>>,
    BalanceReader(key): BalanceReader,
    query: Result<Query<LedgerQuery>, QueryRejection>,
) -> Result<Response, ApiError> {
    let Query(query) = query.map_err(|_| ApiError::InvalidQuery)?;
    validate_range(query.from, query.before)?;
    let csv = state
        .ledger_uc
        .export_csv(&key.merchant_id, query.from, query.before)
        .await?;
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"ledger.csv\"",
            ),
        ],
        csv,
    )
        .into_response())
}
