use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};

use crate::store::StoreError;

pub(crate) enum PspError {
    Unauthorized,
    InvalidRequest(StatusCode),
    NotFound,
    Conflict,
    Internal,
    Outage,
    GatewayTimeout,
}

impl From<StoreError> for PspError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::NotFound => Self::NotFound,
            StoreError::Conflict => Self::Conflict,
            StoreError::Internal => Self::Internal,
        }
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
            Self::Outage => (StatusCode::SERVICE_UNAVAILABLE, "SERVICE_UNAVAILABLE"),
            Self::GatewayTimeout => (StatusCode::GATEWAY_TIMEOUT, "GATEWAY_TIMEOUT"),
        };

        (status, Json(serde_json::json!({"error": {"code": code}}))).into_response()
    }
}
