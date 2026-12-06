use std::sync::Arc;

use axum::{extract::FromRequestParts, http::request::Parts};
use axum_extra::extract::cookie::CookieJar;
use fluxpay_core::{domain::user::UserResponse, utils::constants::SESSION_COOKIE_NAME};

use crate::{errors::ApiError, state::AppState};

pub struct AuthenticatedSession {
    pub session_id: String,
    pub user: UserResponse,
}

impl FromRequestParts<Arc<AppState>> for AuthenticatedSession {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        let cookies = CookieJar::from_headers(&parts.headers);
        let token = cookies
            .get(SESSION_COOKIE_NAME)
            .map(|cookie| cookie.value())
            .filter(|token| !token.is_empty())
            .ok_or(ApiError::Unauthorized)?;

        let (session_id, user) = state
            .user_uc
            .resolve_session(token)
            .await?
            .ok_or(ApiError::Unauthorized)?;

        Ok(Self { session_id, user })
    }
}
