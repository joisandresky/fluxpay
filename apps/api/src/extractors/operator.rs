use std::sync::Arc;

use axum::{
    extract::FromRequestParts,
    http::{header, request::Parts},
};
use sha2::{Digest, Sha256};
use subtle_constant_time_eq::ct_eq;

use crate::{
    errors::ApiError,
    state::{AppState, OperatorRole},
};

pub struct OperatorAuth {
    pub actor: String,
    pub role: OperatorRole,
}

impl OperatorAuth {
    pub fn require_admin(&self) -> Result<(), ApiError> {
        if self.role == OperatorRole::Admin {
            Ok(())
        } else {
            Err(ApiError::OperatorForbidden)
        }
    }
}

impl FromRequestParts<Arc<AppState>> for OperatorAuth {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        let token = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split_once(' '))
            .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("Bearer"))
            .map(|(_, token)| token)
            .ok_or(ApiError::Unauthorized)?;
        let actual: [u8; 32] = Sha256::digest(token.as_bytes()).into();
        if state.operator_credentials.is_empty() {
            let expected = state
                .operator_token_hash
                .as_ref()
                .ok_or(ApiError::Unauthorized)?;
            if !ct_eq(&actual, expected) {
                return Err(ApiError::Unauthorized);
            }
            return Ok(Self {
                actor: "operator".to_owned(),
                role: OperatorRole::Admin,
            });
        }
        for credential in &state.operator_credentials {
            if ct_eq(&actual, &credential.token_hash) {
                return Ok(Self {
                    actor: credential.actor.clone(),
                    role: credential.role,
                });
            }
        }
        Err(ApiError::Unauthorized)
    }
}

mod subtle_constant_time_eq {
    pub fn ct_eq(left: &[u8; 32], right: &[u8; 32]) -> bool {
        let mut diff = 0u8;
        for (a, b) in left.iter().zip(right.iter()) {
            diff |= a ^ b;
        }
        diff == 0
    }
}
