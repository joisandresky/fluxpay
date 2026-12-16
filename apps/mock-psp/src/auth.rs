use anyhow::ensure;
use axum::{
    extract::{Request, State},
    http::header,
    middleware::Next,
    response::{IntoResponse, Response},
};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::error::PspError;

pub(crate) fn token_hash(token: &str) -> anyhow::Result<[u8; 32]> {
    ensure!(
        token.len() >= 32 && token.bytes().all(|byte| byte.is_ascii_graphic()),
        "PSP tokens must have at least 32 printable ASCII characters"
    );
    Ok(Sha256::digest(token).into())
}

pub(crate) async fn authorize(
    State(expected): State<[u8; 32]>,
    req: Request,
    next: Next,
) -> Response {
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
