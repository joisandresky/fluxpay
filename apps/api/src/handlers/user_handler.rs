use std::sync::Arc;

use axum::{
    Router,
    extract::State,
    http::{HeaderMap, HeaderValue, StatusCode},
    routing::{get, post},
};
use fluxpay_core::{
    domain::{
        session::MeResponse,
        user::{AuthLogin, CreateUser, UserResponse},
    },
    utils::constants::{SESSION_COOKIE_MAX_AGE, SESSION_COOKIE_NAME, SESSION_COOKIE_PATH},
};

use crate::{
    errors::ApiError,
    extractors::{auth::AuthenticatedSession, request::ReqJson},
    state::AppState,
    utils::response::SuccessResponse,
};

pub fn build_user_routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/logout", post(logout_user))
        .route("/login", post(login_user))
        .route("/register", post(register_user))
}

pub fn build_me_routes() -> Router<Arc<AppState>> {
    Router::new().route("/", get(me))
}

async fn register_user(
    State(app_state): State<Arc<AppState>>,
    ReqJson(req): ReqJson<CreateUser>,
) -> Result<SuccessResponse<UserResponse>, ApiError> {
    let resp = app_state.user_uc.register_user(req).await?;

    Ok(SuccessResponse::new(resp).with_status(StatusCode::CREATED))
}

async fn login_user(
    State(app_state): State<Arc<AppState>>,
    ReqJson(req): ReqJson<AuthLogin>,
) -> Result<(HeaderMap, SuccessResponse<UserResponse>), ApiError> {
    let (token, user) = app_state.user_uc.authenticate_user(req).await?;
    let secure = if app_state.app_env == "production" {
        "; Secure"
    } else {
        ""
    };
    let cookie = format!(
        "{SESSION_COOKIE_NAME}={token}; Path={SESSION_COOKIE_PATH}; HttpOnly; SameSite=Lax; Max-Age={SESSION_COOKIE_MAX_AGE}{secure}"
    );

    let mut headers = HeaderMap::new();
    headers.insert(
        "Set-Cookie",
        HeaderValue::from_str(&cookie).map_err(|_| ApiError::InternalError)?,
    );

    Ok((headers, SuccessResponse::new(user)))
}

async fn me(
    AuthenticatedSession { user, .. }: AuthenticatedSession,
    State(app_state): State<Arc<AppState>>,
) -> Result<SuccessResponse<MeResponse>, ApiError> {
    let profile = app_state.user_uc.get_me(user).await?;
    Ok(SuccessResponse::new(profile))
}

async fn logout_user(
    AuthenticatedSession { session_id, .. }: AuthenticatedSession,
    State(app_state): State<Arc<AppState>>,
    request_headers: HeaderMap,
) -> Result<(HeaderMap, StatusCode), ApiError> {
    if !request_headers.get(axum::http::header::ORIGIN)
        .is_some_and(|origin| app_state.trusted_origins.iter().any(|trusted| trusted == origin)){
            return Err(ApiError::CsrfOriginDenied);
    }

    app_state.user_uc.revoke_session(&session_id).await?;

    let cookie = format!(
        "{SESSION_COOKIE_NAME}=; Path={SESSION_COOKIE_PATH}; HttpOnly; SameSite=Lax; Max-Age=0"
    );

    let mut headers = HeaderMap::new();
    headers.insert(
        "Set-Cookie",
        HeaderValue::from_str(&cookie).map_err(|_| ApiError::InternalError)?,
    );

    Ok((headers, StatusCode::NO_CONTENT))
}
