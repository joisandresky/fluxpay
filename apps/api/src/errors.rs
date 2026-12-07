use axum::{Json, extract::rejection::JsonRejection, http::StatusCode, response::IntoResponse};
use fluxpay_core::application::errors::{CoreRepositoryError, CoreUsecaseError};
use std::error::Error;
use thiserror::Error;
use validator::ValidationErrors;

use crate::handlers::routes::REQUEST_ID;

#[derive(Debug, Error)]
pub enum ApiError {
    #[error("invalid payment query")]
    InvalidPaymentQuery,

    #[error("idempotency key already used for a different request")]
    IdempotencyConflict,

    #[error("invalid Idempotency-Key header")]
    InvalidIdempotencyKey,

    #[error("payment order already exists")]
    PaymentOrderAlreadyExists,

    #[error("merchant_id is required")]
    InvalidMerchantQuery,

    #[error("invalid API key scopes")]
    InvalidApiKeyScopes,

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
    RouteNotFound,

    #[error("data not found")]
    NotFound,

    #[error("insufficient permissions")]
    Forbidden,

    #[error("method not allowed")]
    MethodNotAllowed,

    #[error("Service Unavailable")]
    Unavailable,

    #[error("request timed out")]
    RequestTimeout,

    #[error("user not found")]
    UserNotFound,

    #[error("owner membership required")]
    OwnerMembershipRequired,

    #[error("user already have membership")]
    UserAlreadyHasMembership,

    #[error("owner membership cannot be removed")]
    OwnerMembershipProtected,

    #[error(transparent)]
    ValidationErrors(#[from] ValidationErrors),
}

impl IntoResponse for ApiError {
    fn into_response(self) -> axum::response::Response {
        let (status, code, message) = match self {
            Self::InvalidPaymentQuery => error_parts(
                StatusCode::BAD_REQUEST,
                "INVALID_PAYMENT_QUERY",
                "Check the payment filters, limit, and cursor",
            ),
            Self::IdempotencyConflict => conflict(
                "IDEMPOTENCY_CONFLICT",
                "Idempotency key was already used for a different request",
            ),
            Self::InvalidIdempotencyKey => error_parts(
                StatusCode::BAD_REQUEST,
                "INVALID_IDEMPOTENCY_KEY",
                "Provide one nonempty Idempotency-Key of at most 255 characters",
            ),
            Self::PaymentOrderAlreadyExists => conflict(
                "ORDER_ALREADY_EXISTS",
                "A payment intent already exists for this order",
            ),
            Self::InvalidMerchantQuery => error_parts(
                StatusCode::BAD_REQUEST,
                "VALIDATION_ERROR",
                "A merchant_id query parameter is required",
            ),
            Self::InvalidApiKeyScopes => error_parts(
                StatusCode::BAD_REQUEST,
                "VALIDATION_ERROR",
                "Provide a nonempty list of distinct, supported API key scopes",
            ),
            Self::Json(err) => error_parts(
                match err {
                    JsonRejection::JsonDataError(_) => StatusCode::BAD_REQUEST,
                    other => other.status(),
                },
                "INVALID_JSON_REQUEST",
                "Could not read the request as JSON",
            ),
            Self::Unauthorized => error_parts(
                StatusCode::UNAUTHORIZED,
                "UNAUTHORIZED",
                "you are not authorized please login!",
            ),
            Self::EmailAlreadyRegistered => conflict(
                "EMAIL_ALREADY_REGISTERED",
                "Email already registered please use another one",
            ),
            Self::DataAlreadyExists => conflict("DATA_ALREADY_EXISTS", "Data is already exists"),
            Self::UserAlreadyHasMembership => {
                conflict("MEMBER_ALREADY_EXISTS", "User is already a merchant member")
            }
            Self::OwnerMembershipProtected => conflict(
                "OWNER_MEMBERSHIP_PROTECTED",
                "Owner membership cannot be removed",
            ),
            Self::Unavailable => error_parts(
                StatusCode::SERVICE_UNAVAILABLE,
                "SERVICE_UNAVAILABLE",
                "Service is currently unavailable",
            ),
            Self::CsrfOriginDenied => forbidden("CSRF_ORIGIN_DENIED", "CSRF origin denied"),
            Self::Forbidden => forbidden("FORBIDDEN", "Insufficient permissions"),
            Self::OwnerMembershipRequired => {
                forbidden("OWNER_MEMBERSHIP_REQUIRED", "only owner can do this :)")
            }
            Self::RouteNotFound => not_found("Route not found"),
            Self::NotFound => not_found("Data not found"),
            Self::UserNotFound => not_found("User not found"),
            Self::MethodNotAllowed => error_parts(
                StatusCode::METHOD_NOT_ALLOWED,
                "METHOD_NOT_ALLOWED",
                "Method not allowed",
            ),
            Self::RequestTimeout => error_parts(
                StatusCode::REQUEST_TIMEOUT,
                "REQUEST_TIMEOUT",
                "Request timed out",
            ),
            Self::MerchantEmailAlreadyExists => conflict(
                "MERCHANT_EMAIL_ALREADY_EXISTS",
                "Merchant email already exists",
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

                error_parts(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", msg)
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
            CoreUsecaseError::RepositoryError(CoreRepositoryError::IdempotencyConflict) => {
                Self::IdempotencyConflict
            }
            CoreUsecaseError::PaymentOrderAlreadyExists => Self::PaymentOrderAlreadyExists,
            CoreUsecaseError::InvalidApiKeyScopes => Self::InvalidApiKeyScopes,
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
            CoreUsecaseError::InvalidCredentials | CoreUsecaseError::InvalidSession => {
                Self::Unauthorized
            }
            CoreUsecaseError::MerchantEmailAlreadyExists => Self::MerchantEmailAlreadyExists,
            CoreUsecaseError::NotFound => Self::NotFound,
            CoreUsecaseError::UserNotFound => Self::UserNotFound,
            CoreUsecaseError::Forbidden => Self::Forbidden,
            CoreUsecaseError::UserAlreadyHasMembership => Self::UserAlreadyHasMembership,
            CoreUsecaseError::OwnerMembershipProtected => Self::OwnerMembershipProtected,
            CoreUsecaseError::OwnerMembershipRequired => Self::OwnerMembershipRequired,
            _ => Self::InternalError,
        }
    }
}

fn error_parts(
    status: StatusCode,
    code: &'static str,
    message: impl Into<String>,
) -> (StatusCode, &'static str, String) {
    (status, code, message.into())
}

fn not_found(message: &str) -> (StatusCode, &'static str, String) {
    error_parts(StatusCode::NOT_FOUND, "NOT_FOUND", message)
}

fn conflict(code: &'static str, message: &str) -> (StatusCode, &'static str, String) {
    error_parts(StatusCode::CONFLICT, code, message)
}

fn forbidden(code: &'static str, message: &str) -> (StatusCode, &'static str, String) {
    error_parts(StatusCode::FORBIDDEN, code, message)
}

fn internal_error(error: impl Error) -> (StatusCode, &'static str, String) {
    tracing::error!(error = ?error, "Request failed");

    error_parts(
        StatusCode::INTERNAL_SERVER_ERROR,
        "INTERNAL_SERVER_ERROR",
        "Internal server error",
    )
}
