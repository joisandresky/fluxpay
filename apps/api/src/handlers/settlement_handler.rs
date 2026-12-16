use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    routing::get,
};
use fluxpay_core::domain::settlement::SettlementDetails;

use crate::{
    dto::common::ListResponse,
    errors::ApiError,
    extractors::payment_auth::BalanceReader,
    state::AppState,
    utils::response::{SuccessResponse, csv_response},
};

pub fn build_settlement_routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", get(list_settlements))
        .route("/export", get(export_settlements))
        .route("/{id}", get(get_settlement))
}

async fn list_settlements(
    State(state): State<Arc<AppState>>,
    BalanceReader(key): BalanceReader,
) -> Result<Json<ListResponse<SettlementDetails>>, ApiError> {
    let settlements = state.settlement_uc.list(&key.merchant_id).await?;
    Ok(Json(ListResponse::new(settlements)))
}

async fn export_settlements(
    State(state): State<Arc<AppState>>,
    BalanceReader(auth): BalanceReader,
) -> Result<axum::response::Response, ApiError> {
    let csv = state.settlement_uc.export_csv(&auth.merchant_id).await?;
    Ok(csv_response(csv, "settlements.csv"))
}

async fn get_settlement(
    State(state): State<Arc<AppState>>,
    BalanceReader(key): BalanceReader,
    Path(id): Path<String>,
) -> Result<SuccessResponse<SettlementDetails>, ApiError> {
    let settlement = state.settlement_uc.get(&key.merchant_id, &id).await?;
    Ok(SuccessResponse::new(settlement))
}
