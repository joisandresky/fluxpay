use std::sync::Arc;

use axum::{
    extract::FromRequestParts,
    http::{HeaderMap, Method, header, request::Parts},
};
use axum_extra::extract::cookie::CookieJar;
use fluxpay_core::{
    domain::{api_key::ApiKey, merchant::MerchantRole},
    utils::constants::SESSION_COOKIE_NAME,
};

use crate::{errors::ApiError, state::AppState};

#[derive(Clone)]
pub struct MerchantAuth {
    pub merchant_id: String,
    pub user_id: Option<String>,
    pub role: Option<MerchantRole>,
    pub key_id: Option<String>,
}

pub struct PaymentWriter(pub ApiKey);

pub struct PaymentCreator(pub MerchantAuth);

pub struct PaymentReader(pub MerchantAuth);

pub struct RefundWriter(pub MerchantAuth);

pub struct RefundReader(pub MerchantAuth);

pub struct BalanceReader(pub MerchantAuth);

pub struct PayoutWriter(pub MerchantAuth);

pub struct PayoutReader(pub MerchantAuth);

pub struct WebhookManager(pub MerchantAuth);

pub struct AnalyticsReader(pub MerchantAuth);

pub struct RoutingReader(pub MerchantAuth);

#[derive(Clone, Copy)]
enum AccessMode {
    Read,
    OwnerWrite,
    OwnerAlways,
}

macro_rules! dual_extractor {
    ($name:ident, $scope:literal, $mode:expr) => {
        impl FromRequestParts<Arc<AppState>> for $name {
            type Rejection = ApiError;

            async fn from_request_parts(
                parts: &mut Parts,
                state: &Arc<AppState>,
            ) -> Result<Self, ApiError> {
                Ok(Self(authorize_merchant(parts, state, $scope, $mode).await?))
            }
        }
    };
}

dual_extractor!(PaymentCreator, "payments:write", AccessMode::OwnerWrite);
dual_extractor!(PaymentReader, "payments:read", AccessMode::Read);
dual_extractor!(RefundReader, "refunds:read", AccessMode::Read);
dual_extractor!(RefundWriter, "refunds:write", AccessMode::OwnerWrite);
dual_extractor!(BalanceReader, "balances:read", AccessMode::Read);
dual_extractor!(PayoutReader, "payouts:read", AccessMode::Read);
dual_extractor!(PayoutWriter, "payouts:write", AccessMode::OwnerWrite);
dual_extractor!(WebhookManager, "webhooks:manage", AccessMode::OwnerAlways);
dual_extractor!(AnalyticsReader, "payments:read", AccessMode::Read);
dual_extractor!(RoutingReader, "payments:read", AccessMode::Read);

impl FromRequestParts<Arc<AppState>> for PaymentWriter {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, ApiError> {
        Ok(Self(
            authorize_payment(&parts.headers, state, "payments:write").await?,
        ))
    }
}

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

async fn authorize_merchant(
    parts: &Parts,
    state: &Arc<AppState>,
    scope: &str,
    mode: AccessMode,
) -> Result<MerchantAuth, ApiError> {
    if parts.headers.contains_key(header::AUTHORIZATION) {
        let key = authorize_payment(&parts.headers, state, scope).await?;
        return Ok(MerchantAuth {
            merchant_id: key.merchant_id,
            user_id: None,
            role: None,
            key_id: Some(key.id),
        });
    }

    let cookies = CookieJar::from_headers(&parts.headers);
    let token = cookies
        .get(SESSION_COOKIE_NAME)
        .map(|cookie| cookie.value())
        .filter(|token| !token.is_empty())
        .ok_or(ApiError::Unauthorized)?;
    let (_, user) = state
        .user_uc
        .resolve_session(token)
        .await?
        .ok_or(ApiError::Unauthorized)?;

    let merchant_id = query_param(parts.uri.query(), "merchant_id")
        .filter(|value| !value.is_empty())
        .ok_or(ApiError::InvalidMerchantQuery)?;

    let role = state
        .merchant_uc
        .member_role(&merchant_id, &user.id)
        .await?
        .ok_or(ApiError::NotFound)?;

    let needs_owner = matches!(mode, AccessMode::OwnerWrite | AccessMode::OwnerAlways);
    if needs_owner && role != MerchantRole::Owner {
        return Err(ApiError::OwnerMembershipRequired);
    }

    let is_mutation = !matches!(parts.method, Method::GET | Method::HEAD);
    if matches!(mode, AccessMode::OwnerWrite)
        || (matches!(mode, AccessMode::OwnerAlways) && is_mutation)
    {
        require_trusted_origin(&parts.headers, state)?;
    }

    Ok(MerchantAuth {
        merchant_id,
        user_id: Some(user.id),
        role: Some(role),
        key_id: None,
    })
}

fn require_trusted_origin(headers: &HeaderMap, state: &AppState) -> Result<(), ApiError> {
    let origin = headers
        .get(header::ORIGIN)
        .ok_or(ApiError::CsrfOriginDenied)?;
    if !state
        .trusted_origins
        .iter()
        .any(|allowed| allowed == origin)
    {
        return Err(ApiError::CsrfOriginDenied);
    }
    Ok(())
}

fn query_param(query: Option<&str>, name: &str) -> Option<String> {
    let query = query?;
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        if percent_decode(key) == name {
            return Some(percent_decode(value));
        }
    }
    None
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' if index + 2 < bytes.len() => {
                let high = (bytes[index + 1] as char).to_digit(16);
                let low = (bytes[index + 2] as char).to_digit(16);
                if let (Some(high), Some(low)) = (high, low) {
                    output.push(((high << 4) | low) as u8);
                    index += 3;
                    continue;
                }
                output.push(bytes[index]);
                index += 1;
            }
            b'+' => {
                output.push(b' ');
                index += 1;
            }
            byte => {
                output.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&output).into_owned()
}
