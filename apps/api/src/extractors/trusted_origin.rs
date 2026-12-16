use std::sync::Arc;

use axum::{
    extract::FromRequestParts,
    http::{header::ORIGIN, request::Parts},
};

use crate::{errors::ApiError, state::AppState};

pub struct TrustedOrigin;

impl FromRequestParts<Arc<AppState>> for TrustedOrigin {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        let origin = parts
            .headers
            .get(ORIGIN)
            .ok_or(ApiError::CsrfOriginDenied)?;

        if !state.trusted_origins.contains(origin) {
            return Err(ApiError::CsrfOriginDenied);
        }

        Ok(Self)
    }
}
