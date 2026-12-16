use std::time::Duration;

use axum::{
    Json,
    extract::{Path, Query, State, rejection::JsonRejection, rejection::QueryRejection},
    http::StatusCode,
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::Utc;
use sqlx::PgPool;
use ulid::Ulid;

use crate::{
    dto::{
        FaultRequest, Method, Operation, OperationRequest, OperationType, ReportCursor, ReportPage,
        ReportQuery,
    },
    error::PspError,
    store::{self, CreateOptions},
};

pub(crate) async fn create_operation(
    State(pool): State<PgPool>,
    request: Result<Json<OperationRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<Operation>), PspError> {
    let Json(request) = request.map_err(|error| PspError::InvalidRequest(error.status()))?;
    if !valid_operation_id(&request.operation_id)
        || request.merchant_ref.len() > 128
        || request.merchant_ref.trim().is_empty()
        || !(1..=1_000_000_000).contains(&request.amount)
        || (!matches!(request.method, Method::CardTest)
            && !matches!(request.operation_type, OperationType::Charge))
        || request.operation_type.requires_authorization() != request.authorization_ref.is_some()
        || request.operation_type.requires_related_ref() != request.related_ref.is_some()
        || request
            .authorization_ref
            .as_ref()
            .is_some_and(|id| id.parse::<Ulid>().is_err())
        || request
            .related_ref
            .as_ref()
            .is_some_and(|id| id.parse::<Ulid>().is_err())
    {
        return Err(PspError::InvalidRequest(StatusCode::BAD_REQUEST));
    }

    let fault = store::consume_fault(&pool, &request.operation_id).await?;
    let mut forced_status = None;
    let mut skip_callback = false;
    let mut duplicate_callback = false;
    let mut lost_response = false;
    if let Some(effect) = &fault {
        match effect.scenario.as_str() {
            "OUTAGE" => return Err(PspError::Outage),
            "DELAY" => {
                let delay = effect.delay_ms.unwrap_or(1000).clamp(0, 60_000);
                tokio::time::sleep(Duration::from_millis(delay as u64)).await;
            }
            "DECLINE" => forced_status = Some("DECLINED"),
            "FAIL_OPERATION" => forced_status = Some("FAILED"),
            "MISSING_CALLBACK" => skip_callback = true,
            "DUPLICATE_CALLBACK" => duplicate_callback = true,
            "LOST_RESPONSE" => lost_response = true,
            _ => {}
        }
    }

    let (inserted, operation) = store::create(
        &pool,
        &request,
        CreateOptions {
            forced_status,
            skip_callback,
            duplicate_callback,
        },
    )
    .await?;
    if lost_response {
        return Err(PspError::GatewayTimeout);
    }
    let status = if inserted {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(operation)))
}

pub(crate) async fn get_operation(
    State(pool): State<PgPool>,
    Path(operation_id): Path<String>,
) -> Result<Json<Operation>, PspError> {
    if !valid_operation_id(&operation_id) {
        return Err(PspError::InvalidRequest(StatusCode::BAD_REQUEST));
    }

    Ok(Json(store::get(&pool, &operation_id).await?))
}

pub(crate) async fn confirm_operation(
    State(pool): State<PgPool>,
    Path(operation_id): Path<String>,
) -> Result<Json<Operation>, PspError> {
    if !valid_operation_id(&operation_id) {
        return Err(PspError::InvalidRequest(StatusCode::BAD_REQUEST));
    }
    Ok(Json(store::confirm(&pool, &operation_id).await?))
}

pub(crate) async fn reports(
    State(pool): State<PgPool>,
    query: Result<Query<ReportQuery>, QueryRejection>,
) -> Result<Json<ReportPage>, PspError> {
    let Query(query) = query.map_err(|_| PspError::InvalidRequest(StatusCode::BAD_REQUEST))?;
    let limit = i64::from(query.limit.unwrap_or(25));
    if !(1..=100).contains(&limit) {
        return Err(PspError::InvalidRequest(StatusCode::BAD_REQUEST));
    }
    let cursor = match query.cursor {
        None => None,
        Some(raw) => {
            if raw.len() > 512 {
                return Err(PspError::InvalidRequest(StatusCode::BAD_REQUEST));
            }
            let decoded = URL_SAFE_NO_PAD
                .decode(raw)
                .map_err(|_| PspError::InvalidRequest(StatusCode::BAD_REQUEST))?;
            let cursor: ReportCursor = serde_json::from_slice(&decoded)
                .map_err(|_| PspError::InvalidRequest(StatusCode::BAD_REQUEST))?;
            Some((cursor.created_at, cursor.operation_id))
        }
    };

    let (data, has_more, totals) = store::report(&pool, cursor, limit).await?;
    let next_cursor = if has_more {
        data.last().and_then(|last| {
            serde_json::to_vec(&ReportCursor {
                created_at: last.created_at,
                operation_id: last.operation_id.clone(),
            })
            .ok()
            .map(|bytes| URL_SAFE_NO_PAD.encode(bytes))
        })
    } else {
        None
    };
    Ok(Json(ReportPage {
        data,
        next_cursor,
        as_of: Utc::now(),
        totals,
    }))
}

pub(crate) async fn configure_fault(
    State(pool): State<PgPool>,
    request: Result<Json<FaultRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<serde_json::Value>), PspError> {
    let Json(request) = request.map_err(|error| PspError::InvalidRequest(error.status()))?;
    const SCENARIOS: &[&str] = &[
        "OUTAGE",
        "LOST_RESPONSE",
        "DECLINE",
        "FAIL_OPERATION",
        "MISSING_CALLBACK",
        "DUPLICATE_CALLBACK",
        "DELAY",
    ];
    let count = request.count.unwrap_or(1);
    let delay_ms = request.delay_ms;
    if !SCENARIOS.contains(&request.scenario.as_str())
        || !(1..=100).contains(&count)
        || delay_ms.is_some_and(|delay| !(0..=60_000).contains(&delay))
        || request
            .operation_id
            .as_deref()
            .is_some_and(|id| !valid_operation_id(id))
    {
        return Err(PspError::InvalidRequest(StatusCode::BAD_REQUEST));
    }
    let result = store::record_fault(
        &pool,
        &request.scenario,
        request.operation_id.as_deref(),
        count,
        delay_ms,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(result)))
}

fn valid_operation_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}
