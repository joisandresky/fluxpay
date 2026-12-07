use std::sync::Arc;

use axum::{
    Router,
    extract::{FromRequestParts, State},
    http::{HeaderMap, StatusCode, header, request::Parts},
    response::IntoResponse,
    routing::post,
};
use fluxpay_core::domain::{api_key::ApiKey, payment::CreatePayment};

use crate::{
    errors::ApiError, extractors::request::ReqJson, state::AppState,
    utils::response::SuccessResponse,
};

struct PaymentWriter(ApiKey);

impl FromRequestParts<Arc<AppState>> for PaymentWriter {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, ApiError> {
        let authorization = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .ok_or(ApiError::Unauthorized)?;
        let mut fields = authorization.split_ascii_whitespace();
        let (Some(scheme), Some(token), None) = (fields.next(), fields.next(), fields.next())
        else {
            return Err(ApiError::Unauthorized);
        };
        if !scheme.eq_ignore_ascii_case("Bearer") {
            return Err(ApiError::Unauthorized);
        }
        Ok(Self(
            state.api_key_uc.authorize(token, "payments:write").await?,
        ))
    }
}

pub fn build_payment_routes() -> Router<Arc<AppState>> {
    Router::new().route("/", post(create_payment))
}

async fn create_payment(
    State(state): State<Arc<AppState>>,
    PaymentWriter(key): PaymentWriter,
    headers: HeaderMap,
    ReqJson(request): ReqJson<CreatePayment>,
) -> Result<impl IntoResponse, ApiError> {
    let mut keys = headers.get_all("idempotency-key").iter();
    let idempotency_key = keys
        .next()
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.trim().is_empty() && value.len() <= 255)
        .ok_or(ApiError::InvalidIdempotencyKey)?;
    if keys.next().is_some() {
        return Err(ApiError::InvalidIdempotencyKey);
    }

    let payment = state
        .payment_uc
        .create(&key, idempotency_key, request)
        .await?;
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        SuccessResponse::new(payment).with_status(StatusCode::CREATED),
    ))
}
