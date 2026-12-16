use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, Query, State, rejection::QueryRejection},
    http::{HeaderMap, StatusCode, header},
    response::IntoResponse,
    routing::{get, post},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use fluxpay_core::{
    application::errors::CoreRepositoryError,
    domain::payment::{
        CreatePayment, PaymentClosure, PaymentCreationActor, PaymentCursor, PaymentDetail,
        PaymentFilters,
    },
};
use fluxpay_infra::repositories::pg_provider_jobs::EnqueuePaymentError;
use serde::Serialize;

use crate::{
    dto::payment::{PaymentList, PaymentQuery},
    errors::ApiError,
    extractors::{
        payment_auth::{PaymentReader, PaymentWriter},
        request::ReqJson,
    },
    state::AppState,
    utils::response::{SuccessResponse, csv_response},
};

pub fn build_payment_routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", get(list_payments).post(create_payment))
        .route("/export", get(export_payments))
        .route("/{id}", get(get_payment))
        .route("/{id}/capture", post(capture_payment))
        .route("/{id}/cancel", post(cancel_payment))
        .route(
            "/{id}/refunds",
            axum::routing::post(crate::handlers::refund_handler::create_refund),
        )
}

pub(crate) fn idempotency_key(headers: &HeaderMap) -> Result<&str, ApiError> {
    let mut keys = headers.get_all("idempotency-key").iter();
    let value = keys
        .next()
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.trim().is_empty() && value.len() <= 255)
        .ok_or(ApiError::InvalidIdempotencyKey)?;
    if keys.next().is_some() {
        return Err(ApiError::InvalidIdempotencyKey);
    }
    Ok(value)
}

#[derive(Serialize)]
struct PaymentActionResult {
    payment_id: String,
    status: String,
    operation_id: Option<String>,
}

fn map_action_error(error: EnqueuePaymentError) -> ApiError {
    match error {
        EnqueuePaymentError::NotFound => ApiError::NotFound,
        EnqueuePaymentError::UnsupportedCaptureMode
        | EnqueuePaymentError::Repository(CoreRepositoryError::Conflict)
        | EnqueuePaymentError::Repository(CoreRepositoryError::StateConflict) => {
            ApiError::StateConflict
        }
        EnqueuePaymentError::NoProvider
        | EnqueuePaymentError::Repository(CoreRepositoryError::Unavailable) => {
            ApiError::Unavailable
        }
        EnqueuePaymentError::Repository(_) => ApiError::InternalError,
    }
}

async fn capture_payment(
    State(state): State<Arc<AppState>>,
    PaymentWriter(auth): PaymentWriter,
    Path(id): Path<String>,
) -> Result<(StatusCode, SuccessResponse<PaymentActionResult>), ApiError> {
    let operation_id = state
        .provider_jobs
        .enqueue_capture(&auth.merchant_id, &id)
        .await
        .map_err(map_action_error)?;
    let payment = state.payment_uc.get(&auth.merchant_id, &id).await?;
    Ok((
        StatusCode::ACCEPTED,
        SuccessResponse::new(PaymentActionResult {
            payment_id: id,
            status: payment.payment.status,
            operation_id: Some(operation_id),
        }),
    ))
}

async fn cancel_payment(
    State(state): State<Arc<AppState>>,
    PaymentWriter(auth): PaymentWriter,
    Path(id): Path<String>,
) -> Result<(StatusCode, SuccessResponse<PaymentActionResult>), ApiError> {
    let operation_id = state
        .provider_jobs
        .close_payment(&auth.merchant_id, &id, PaymentClosure::Cancel)
        .await
        .map_err(map_action_error)?;
    let payment = state.payment_uc.get(&auth.merchant_id, &id).await?;
    let status_code = if operation_id.is_some() {
        StatusCode::ACCEPTED
    } else {
        StatusCode::OK
    };
    Ok((
        status_code,
        SuccessResponse::new(PaymentActionResult {
            payment_id: id,
            status: payment.payment.status,
            operation_id,
        }),
    ))
}

async fn get_payment(
    State(state): State<Arc<AppState>>,
    PaymentReader(key): PaymentReader,
    Path(id): Path<String>,
) -> Result<SuccessResponse<PaymentDetail>, ApiError> {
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

async fn export_payments(
    State(state): State<Arc<AppState>>,
    PaymentReader(auth): PaymentReader,
    query: Result<Query<PaymentQuery>, QueryRejection>,
) -> Result<axum::response::Response, ApiError> {
    let Query(query) = query.map_err(|_| ApiError::InvalidPaymentQuery)?;
    let order_ref = query.order_ref.map(|value| value.trim().to_owned());
    if order_ref.as_ref().is_some_and(String::is_empty)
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
        cursor: None,
        limit: 100,
    };
    let csv = state
        .payment_uc
        .export_csv(&auth.merchant_id, filters)
        .await?;
    Ok(csv_response(csv, "payments.csv"))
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
    PaymentWriter(auth): PaymentWriter,
    headers: HeaderMap,
    ReqJson(request): ReqJson<CreatePayment>,
) -> Result<impl IntoResponse, ApiError> {
    let idempotency_key = idempotency_key(&headers)?;
    let actor = PaymentCreationActor {
        merchant_id: auth.merchant_id,
        api_key_id: auth.key_id,
        user_id: auth.user_id,
    };

    let payment = state
        .payment_uc
        .create(&actor, idempotency_key, request)
        .await?;

    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        SuccessResponse::new(payment).with_status(StatusCode::CREATED),
    ))
}
