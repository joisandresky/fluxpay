use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Query, State, rejection::QueryRejection},
    routing::get,
};
use fluxpay_core::domain::analytics::AnalyticsSummary;

use crate::{
    dto::analytics::AnalyticsQuery, errors::ApiError, extractors::payment_auth::AnalyticsReader,
    state::AppState, utils::response::SuccessResponse,
};

pub fn build_analytics_routes() -> Router<Arc<AppState>> {
    Router::new().route("/api/v1/analytics", get(analytics))
}

async fn analytics(
    State(state): State<Arc<AppState>>,
    AnalyticsReader(_auth): AnalyticsReader,
    query: Result<Query<AnalyticsQuery>, QueryRejection>,
) -> Result<Json<SuccessResponse<AnalyticsSummary>>, ApiError> {
    let Query(query) = query.map_err(|_| ApiError::InvalidQuery)?;
    let summary = state
        .analytics_uc
        .summary(
            &_auth.merchant_id,
            query.from,
            query.before,
            query.bucket.as_deref(),
        )
        .await?;
    Ok(Json(SuccessResponse::new(summary)))
}
