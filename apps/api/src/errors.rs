use axum::{Json, extract::rejection::JsonRejection, http::StatusCode, response::IntoResponse};
use fluxpay_core::application::errors::{CoreRepositoryError, CoreUsecaseError};
use std::error::Error;
use thiserror::Error;
use validator::ValidationErrors;

use crate::handlers::routes::REQUEST_ID;

#[derive(Debug, Error)]
pub enum ApiError {
    #[error(transparent)]
    Json(#[from] JsonRejection),

    #[error("unauthorized")]
    Unauthorized,

    #[error("email already registered")]
    EmailAlreadyRegistered,

    #[error("merchant email already exists")]
    MerchantEmailAlreadyExists,

    #[error("data is already exists")]
    DataAlreadyExists,

    #[error("Internal Server Error")]
    InternalError,

    #[error("CSRF origin denied")]
    CsrfOriginDenied,

    #[error("route not found")]
    NotFound,

    #[error("method not allowed")]
    MethodNotAllowed,

    #[error("Service Unavailable")]
    Unavailable,

    #[error("request timed out")]
    RequestTimeout,

    #[error(transparent)]
    ValidationErrors(#[from] ValidationErrors),
}

impl IntoResponse for ApiError {
    fn into_response(self) -> axum::response::Response {
        let (status, code, message): (StatusCode, &'static str, String) = match self {
            Self::Json(err) => (
                match err {
                    JsonRejection::JsonDataError(_) => StatusCode::BAD_REQUEST,
                    other => other.status(),
                },
                "INVALID_JSON_REQUEST",
                "Could not read the request as JSON".to_owned(),
            ),
            Self::Unauthorized => (
                StatusCode::UNAUTHORIZED,
                "UNAUTHORIZED",
                "you are not authorized please login!".to_owned(),
            ),
            Self::EmailAlreadyRegistered => (
                StatusCode::CONFLICT,
                "EMAIL_ALREADY_REGISTERED",
                "Email already registered please use another one".to_owned(),
            ),
            Self::DataAlreadyExists => (
                StatusCode::CONFLICT,
                "DATA_ALREADY_EXISTS",
                "Data is already exists".to_owned(),
            ),
            Self::Unavailable => (
                StatusCode::SERVICE_UNAVAILABLE,
                "SERVICE_UNAVAILABLE",
                "Service is currently unavailable".to_owned(),
            ),
            Self::CsrfOriginDenied => (
                StatusCode::FORBIDDEN,
                "CSRF_ORIGIN_DENIED",
                "CSRF origin denied".to_owned(),
            ),
            Self::NotFound => (
                StatusCode::NOT_FOUND,
                "NOT_FOUND",
                "Route not found".to_owned(),
            ),
            Self::MethodNotAllowed => (
                StatusCode::METHOD_NOT_ALLOWED,
                "METHOD_NOT_ALLOWED",
                "Method not allowed".to_owned(),
            ),
            Self::RequestTimeout => (
                StatusCode::REQUEST_TIMEOUT,
                "REQUEST_TIMEOUT",
                "Request timed out".to_owned(),
            ),
            Self::MerchantEmailAlreadyExists => (
                StatusCode::CONFLICT,
                "MERCHANT_EMAIL_ALREADY_EXISTS",
                "Merchant email already exists".to_owned(),
            ),
            Self::ValidationErrors(err) => {
                let msg = err
                    .field_errors()
                    .iter()
                    .map(|(field, errors)| {
                        let messages: Vec<String> = errors
                            .iter()
                            .map(|error| {
                                if let Some(message) = &error.message {
                                    message.to_string()
                                } else {
                                    format!("Invalid value for field: {}", field)
                                }
                            })
                            .collect();
                        messages.join(", ")
                    })
                    .collect::<Vec<String>>()
                    .join(", ");

                (StatusCode::BAD_REQUEST, "VALIDATION_ERROR", msg)
            }
            err => internal_error(err),
        };

        (
            status,
            Json(serde_json::json!({
                "success": false,
                "error": {
                    "code": code,
                    "message": message,
                    "request_id": REQUEST_ID.try_with(Clone::clone).ok(),
                }
            })),
        )
            .into_response()
    }
}

impl From<CoreUsecaseError> for ApiError {
    fn from(value: CoreUsecaseError) -> Self {
        match value {
            CoreUsecaseError::EmailAlreadyRegistered => Self::EmailAlreadyRegistered,
            CoreUsecaseError::RepositoryError(CoreRepositoryError::Conflict) => {
                Self::DataAlreadyExists
            }
            CoreUsecaseError::RepositoryError(CoreRepositoryError::Unexpected) => {
                Self::InternalError
            }
            CoreUsecaseError::RepositoryError(CoreRepositoryError::Unavailable) => {
                Self::Unavailable
            }
            CoreUsecaseError::ValidationErrors(err) => Self::ValidationErrors(err),
            CoreUsecaseError::InvalidCredentials => Self::Unauthorized,
            CoreUsecaseError::InvalidSession => Self::Unauthorized,
            CoreUsecaseError::MerchantEmailAlreadyExists => Self::MerchantEmailAlreadyExists,
            _ => Self::InternalError,
        }
    }
}

fn internal_error(error: impl Error) -> (StatusCode, &'static str, String) {
    tracing::error!(error = ?error, "Request failed");

    (
        StatusCode::INTERNAL_SERVER_ERROR,
        "INTERNAL_SERVER_ERROR",
        "Internal server error".to_owned(),
    )
}
