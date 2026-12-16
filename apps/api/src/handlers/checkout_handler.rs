use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use fluxpay_core::domain::checkout::CheckoutContext;

use crate::{
    dto::checkout::ConfirmCheckout, errors::ApiError, extractors::request::ReqJson,
    state::AppState, views::checkout,
};

pub fn build_checkout_routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/checkout/{token}", get(page))
        .route("/api/v1/checkout/{token}", get(context))
        .route("/api/v1/checkout/{token}/status", get(context))
        .route("/api/v1/checkout/{token}/confirm", post(confirm))
        .route("/api/v1/checkout/{token}/qr", get(qr))
        .layer(middleware::from_fn(protect_checkout))
}

async fn protect_checkout(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    headers.insert("referrer-policy", "no-referrer".parse().unwrap());
    headers.insert("x-content-type-options", "nosniff".parse().unwrap());
    headers.insert(
        "content-security-policy",
        "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; connect-src 'self'; img-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'"
            .parse().unwrap(),
    );
    response
}

async fn page(
    State(state): State<Arc<AppState>>,
    Path(token): Path<String>,
) -> Result<Html<&'static str>, ApiError> {
    state.checkout_uc.get(&token).await?;
    Ok(Html(checkout::PAGE))
}

async fn context(
    State(state): State<Arc<AppState>>,
    Path(token): Path<String>,
) -> Result<Json<CheckoutContext>, ApiError> {
    Ok(Json(state.checkout_uc.context(&token).await?))
}

async fn confirm(
    State(state): State<Arc<AppState>>,
    Path(token): Path<String>,
    ReqJson(request): ReqJson<ConfirmCheckout>,
) -> Result<impl IntoResponse, ApiError> {
    let result = state.checkout_uc.confirm(&token, request.method).await?;
    Ok((StatusCode::ACCEPTED, Json(result)))
}

async fn qr(
    State(state): State<Arc<AppState>>,
    Path(token): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let info = state.checkout_uc.get(&token).await?;
    let reference = info
        .reference
        .filter(|_| info.method.as_deref() == Some("QR_TEST"))
        .ok_or(ApiError::CheckoutQrNotFound)?;
    let svg = checkout::qr_svg(&reference).map_err(|_| ApiError::InternalError)?;

    Ok(([(header::CONTENT_TYPE, "image/svg+xml")], svg))
}
