use anyhow::ensure;
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Request, State, rejection::JsonRejection},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use subtle::ConstantTimeEq;
use ulid::Ulid;

pub fn router(pool: PgPool, service_token: &str) -> anyhow::Result<Router> {
    ensure!(
        service_token.len() >= 32 && service_token.bytes().all(|byte| byte.is_ascii_graphic()),
        "PSP_SERVICE_TOKEN must have at least 32 printable ASCII characters"
    );

    let token_hash: [u8; 32] = Sha256::digest(service_token).into();
    Ok(Router::new()
        .route("/operations", post(create_operation))
        .route("/operations/{operation_id}", get(get_operation))
        .route_layer(middleware::from_fn_with_state(token_hash, authorize))
        .layer(DefaultBodyLimit::max(4096))
        .with_state(pool))
}

async fn authorize(State(expected): State<[u8; 32]>, req: Request, next: Next) -> Response {
    if let Some(token) = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("Bearer"))
        .map(|(_, token)| token)
    {
        let actual: [u8; 32] = Sha256::digest(token).into();
        if bool::from(actual.ct_eq(&expected)) {
            return next.run(req).await;
        }
    }

    PspError::Unauthorized.into_response()
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum OperationType {
    Charge,
    Authorize,
    Capture,
    Void,
}

impl OperationType {
    fn as_str(self) -> &'static str {
        match self {
            Self::Charge => "CHARGE",
            Self::Authorize => "AUTHORIZE",
            Self::Capture => "CAPTURE",
            Self::Void => "VOID",
        }
    }

    fn requires_authorization(self) -> bool {
        matches!(self, Self::Capture | Self::Void)
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum Method {
    CardTest,
}

#[derive(Deserialize, Serialize)]
enum Currency {
    #[serde(rename = "IDR")]
    Idr,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct OperationRequest {
    operation_id: String,
    #[serde(rename = "type")]
    operation_type: OperationType,
    merchant_ref: String,
    amount: i64,
    currency: Currency,
    method: Method,
    #[serde(skip_serializing_if = "Option::is_none")]
    authorization_ref: Option<String>,
}

#[derive(Serialize)]
struct Operation {
    operation_id: String,
    #[serde(rename = "type")]
    operation_type: String,
    merchant_ref: String,
    amount: i64,
    currency: Currency,
    method: Method,
    #[serde(skip_serializing_if = "Option::is_none")]
    authorization_ref: Option<String>,
    provider_ref: String,
    status: String,
    version: i32,
}

#[derive(sqlx::FromRow)]
struct StoredOperation {
    operation_id: String,
    merchant_ref: String,
    amount: i64,
    provider_ref: String,
    status: String,
    version: i32,
    request_fingerprint: Vec<u8>,
    kind: String,
    authorization_ref: Option<String>,
}

impl From<StoredOperation> for Operation {
    fn from(stored: StoredOperation) -> Self {
        Self {
            operation_id: stored.operation_id,
            operation_type: stored.kind,
            merchant_ref: stored.merchant_ref,
            amount: stored.amount,
            currency: Currency::Idr,
            method: Method::CardTest,
            authorization_ref: stored.authorization_ref,
            provider_ref: stored.provider_ref,
            status: stored.status,
            version: stored.version,
        }
    }
}

enum PspError {
    Unauthorized,
    InvalidRequest(StatusCode),
    NotFound,
    Conflict,
    Internal,
}

impl From<sqlx::Error> for PspError {
    fn from(_: sqlx::Error) -> Self {
        Self::Internal
    }
}

impl IntoResponse for PspError {
    fn into_response(self) -> Response {
        let (status, code) = match self {
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, "UNAUTHORIZED"),
            Self::InvalidRequest(status) => (status, "INVALID_REQUEST"),
            Self::NotFound => (StatusCode::NOT_FOUND, "OPERATION_NOT_FOUND"),
            Self::Conflict => (StatusCode::CONFLICT, "OPERATION_CONFLICT"),
            Self::Internal => (StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR"),
        };

        (status, Json(serde_json::json!({"error": {"code": code}}))).into_response()
    }
}

async fn create_operation(
    State(pool): State<PgPool>,
    request: Result<Json<OperationRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<Operation>), PspError> {
    let Json(request) = request.map_err(|error| PspError::InvalidRequest(error.status()))?;
    if !valid_operation_id(&request.operation_id)
        || request.merchant_ref.len() > 128
        || request.merchant_ref.trim().is_empty()
        || !(1..=1_000_000_000).contains(&request.amount)
        || request.operation_type.requires_authorization() != request.authorization_ref.is_some()
        || request
            .authorization_ref
            .as_ref()
            .is_some_and(|id| id.parse::<Ulid>().is_err())
    {
        return Err(PspError::InvalidRequest(StatusCode::BAD_REQUEST));
    }

    let payload = serde_json::to_vec(&request).map_err(|_| PspError::Internal)?;
    let fingerprint = Sha256::digest(payload);
    let mut tx = pool
        .begin_with("BEGIN ISOLATION LEVEL READ COMMITTED")
        .await?;

    if let Some(reference) = &request.authorization_ref {
        let valid: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM operations WHERE provider_ref = $1
             AND kind = 'AUTHORIZE' AND merchant_ref = $2 AND amount = $3)",
        )
        .bind(reference)
        .bind(&request.merchant_ref)
        .bind(request.amount)
        .fetch_one(&mut *tx)
        .await?;
        if !valid {
            return Err(PspError::Conflict);
        }
    }

    let inserted = sqlx::query(
        "INSERT INTO operations (operation_id, merchant_ref, amount, provider_ref, request_fingerprint, kind, authorization_ref)
         VALUES ($1, $2, $3, $4, $5, $6, $7)
         ON CONFLICT DO NOTHING",
    )
    .bind(&request.operation_id)
    .bind(&request.merchant_ref)
    .bind(request.amount)
    .bind(Ulid::generate().to_string())
    .bind(&fingerprint[..])
    .bind(request.operation_type.as_str())
    .bind(&request.authorization_ref)
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1;

    let operation = find_operation(&mut tx, &request.operation_id)
        .await?
        .ok_or(PspError::Conflict)?;
    if operation.request_fingerprint != fingerprint.as_slice() {
        return Err(PspError::Conflict);
    }

    let status = if inserted {
        sqlx::query("INSERT INTO operation_events (operation_id, event_id) VALUES ($1, $2)")
            .bind(&request.operation_id)
            .bind(Ulid::generate().to_string())
            .execute(&mut *tx)
            .await?;
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };

    tx.commit().await?;
    Ok((status, Json(operation.into())))
}

async fn get_operation(
    State(pool): State<PgPool>,
    Path(operation_id): Path<String>,
) -> Result<Json<Operation>, PspError> {
    if !valid_operation_id(&operation_id) {
        return Err(PspError::InvalidRequest(StatusCode::BAD_REQUEST));
    }

    let mut connection = pool.acquire().await?;
    let operation = find_operation(&mut connection, &operation_id)
        .await?
        .ok_or(PspError::NotFound)?;

    Ok(Json(operation.into()))
}

fn valid_operation_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

async fn find_operation(
    connection: &mut sqlx::PgConnection,
    operation_id: &str,
) -> Result<Option<StoredOperation>, sqlx::Error> {
    sqlx::query_as(
        "SELECT operation_id, merchant_ref, amount, provider_ref, status, version, request_fingerprint, kind, authorization_ref
         FROM operations WHERE operation_id = $1",
    )
    .bind(operation_id)
    .fetch_optional(connection)
    .await
}
