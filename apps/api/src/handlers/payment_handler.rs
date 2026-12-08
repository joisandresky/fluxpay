use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{FromRequestParts, Path, Query, State, rejection::QueryRejection},
    http::{HeaderMap, StatusCode, header, request::Parts},
    response::IntoResponse,
    routing::get,
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Utc};
use fluxpay_core::domain::{
    api_key::ApiKey,
    payment::{CreatePayment, PaymentCursor, PaymentDetails, PaymentFilters, PaymentStatus},
};
use serde::{Deserialize, Serialize};

use crate::{
    errors::ApiError, extractors::request::ReqJson, state::AppState,
    utils::response::SuccessResponse,
};

struct PaymentWriter(ApiKey);

struct PaymentReader(ApiKey);

impl FromRequestParts<Arc<AppState>> for PaymentWriter {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, ApiError> {
        Ok(Self(
            authorize_payment(&parts.headers, state, "payments:write").await?,
        ))
    }
}

impl FromRequestParts<Arc<AppState>> for PaymentReader {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, ApiError> {
        Ok(Self(
            authorize_payment(&parts.headers, state, "payments:read").await?,
        ))
    }
}

async fn authorize_payment(
    headers: &HeaderMap,
    state: &AppState,
    scope: &str,
) -> Result<ApiKey, ApiError> {
    let authorization = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .ok_or(ApiError::Unauthorized)?;

    let mut fields = authorization.split_ascii_whitespace();
    let (Some(scheme), Some(token), None) = (fields.next(), fields.next(), fields.next()) else {
        return Err(ApiError::Unauthorized);
    };

    if !scheme.eq_ignore_ascii_case("Bearer") {
        return Err(ApiError::Unauthorized);
    }

    Ok(state.api_key_uc.authorize(token, scope).await?)
}

#[derive(Deserialize)]
struct PaymentQuery {
    status: Option<PaymentStatus>,
    order_ref: Option<String>,
    created_from: Option<DateTime<Utc>>,
    created_before: Option<DateTime<Utc>>,
    cursor: Option<String>,
    limit: Option<u16>,
}

#[derive(Serialize)]
struct PaymentList {
    data: Vec<PaymentDetails>,
    next_cursor: Option<String>,
}

pub fn build_payment_routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", get(list_payments).post(create_payment))
        .route("/{id}", get(get_payment))
}

async fn get_payment(
    State(state): State<Arc<AppState>>,
    PaymentReader(key): PaymentReader,
    Path(id): Path<String>,
) -> Result<SuccessResponse<PaymentDetails>, ApiError> {
    let payment = state.payment_uc.get(&key.merchant_id, &id).await?;
    Ok(SuccessResponse::new(payment))
}

async fn list_payments(
    State(state): State<Arc<AppState>>,
    PaymentReader(key): PaymentReader,
    query: Result<Query<PaymentQuery>, QueryRejection>,
) -> Result<Json<PaymentList>, ApiError> {
    let Query(query) = query.map_err(|_| ApiError::InvalidPaymentQuery)?;
    let limit = query.limit.unwrap_or(25);
    let order_ref = query.order_ref.map(|value| value.trim().to_owned());

    if !(1..=100).contains(&limit)
        || order_ref.as_ref().is_some_and(String::is_empty)
        || query
            .created_from
            .zip(query.created_before)
            .is_some_and(|(from, before)| from >= before)
    {
        return Err(ApiError::InvalidPaymentQuery);
    }

    let filters = PaymentFilters {
        status: query.status,
        order_ref,
        created_from: query.created_from,
        created_before: query.created_before,
        cursor: query.cursor.as_deref().map(decode_cursor).transpose()?,
        limit,
    };

    let (data, cursor) = state.payment_uc.list(&key.merchant_id, &filters).await?;
    let next_cursor = cursor
        .map(|cursor| {
            serde_json::to_vec(&cursor)
                .map(|bytes| URL_SAFE_NO_PAD.encode(bytes))
                .map_err(|_| ApiError::InternalError)
        })
        .transpose()?;

    Ok(Json(PaymentList { data, next_cursor }))
}

fn decode_cursor(value: &str) -> Result<PaymentCursor, ApiError> {
    if value.len() > 512 {
        return Err(ApiError::InvalidPaymentQuery);
    }

    let decoded = URL_SAFE_NO_PAD
        .decode(value)
        .map_err(|_| ApiError::InvalidPaymentQuery)?;
    let cursor: PaymentCursor =
        serde_json::from_slice(&decoded).map_err(|_| ApiError::InvalidPaymentQuery)?;

    let id = cursor
        .id
        .parse::<ulid::Ulid>()
        .map_err(|_| ApiError::InvalidPaymentQuery)?;
    if id.to_string() != cursor.id {
        return Err(ApiError::InvalidPaymentQuery);
    }

    Ok(cursor)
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
