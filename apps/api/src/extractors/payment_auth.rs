use std::sync::Arc;

use axum::{
    extract::FromRequestParts,
    http::{HeaderMap, header, request::Parts},
};
use fluxpay_core::domain::api_key::ApiKey;

use crate::{errors::ApiError, state::AppState};

pub struct PaymentWriter(pub ApiKey);

pub struct PaymentReader(pub ApiKey);

pub struct RefundWriter(pub ApiKey);

pub struct RefundReader(pub ApiKey);

pub struct BalanceReader(pub ApiKey);

pub struct PayoutWriter(pub ApiKey);

pub struct PayoutReader(pub ApiKey);

pub struct WebhookManager(pub ApiKey);

macro_rules! scoped_extractor {
    ($name:ident, $scope:literal) => {
        impl FromRequestParts<Arc<AppState>> for $name {
            type Rejection = ApiError;

            async fn from_request_parts(
                parts: &mut Parts,
                state: &Arc<AppState>,
            ) -> Result<Self, ApiError> {
                Ok(Self(
                    authorize_payment(&parts.headers, state, $scope).await?,
                ))
            }
        }
    };
}

scoped_extractor!(PaymentWriter, "payments:write");
scoped_extractor!(PaymentReader, "payments:read");
scoped_extractor!(RefundWriter, "refunds:write");
scoped_extractor!(RefundReader, "refunds:read");
scoped_extractor!(BalanceReader, "balances:read");
scoped_extractor!(PayoutWriter, "payouts:write");
scoped_extractor!(PayoutReader, "payouts:read");
scoped_extractor!(WebhookManager, "webhooks:manage");

pub(crate) async fn authorize_payment(
    headers: &HeaderMap,
    state: &AppState,
    scope: &str,
) -> Result<ApiKey, ApiError> {
    let authorization = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .ok_or(ApiError::Unauthorized)?;

    let mut fields = authorization.split_ascii_whitespace();
    let (Some(scheme), Some(token), None) = (fields.next(), fields.next(), fields.next()) else {
        return Err(ApiError::Unauthorized);
    };

    if !scheme.eq_ignore_ascii_case("Bearer") {
        return Err(ApiError::Unauthorized);
    }

    Ok(state.api_key_uc.authorize(token, scope).await?)
}
