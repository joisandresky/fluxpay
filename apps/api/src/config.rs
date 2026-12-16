use anyhow::{Context, ensure};
use axum::http::{HeaderValue, Uri};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use envconfig::Envconfig;
use fluxpay_infra::provider_routing::ProviderRouting;
use sha2::{Digest, Sha256};

use crate::state::{OperatorCredential, OperatorRole};

#[derive(Clone, Envconfig)]
pub struct ApiConfig {
    #[envconfig(from = "APP_ENV", default = "local")]
    pub app_env: String,

    #[envconfig(from = "APP_HOST", default = "127.0.0.1")]
    pub app_host: String,

    #[envconfig(from = "APP_PORT", default = "8080")]
    pub app_port: u16,

    #[envconfig(from = "LOG_FORMAT", default = "json")]
    pub log_format: String,

    #[envconfig(from = "DATABASE_URL")]
    pub db_url: String,

    #[envconfig(from = "CORS_ALLOWED_ORIGINS", default = "")]
    cors_allowed_origins: String,

    #[envconfig(from = "CHECKOUT_BASE_URL", default = "http://127.0.0.1:8080")]
    checkout_base_url: String,

    #[envconfig(from = "IDEMPOTENCY_ENCRYPTION_KEY")]
    idempotency_encryption_key: String,

    #[envconfig(from = "IDEMPOTENCY_ENCRYPTION_KEY_PREVIOUS", default = "")]
    idempotency_encryption_key_previous: String,

    #[envconfig(from = "PSP_ROUTING_JSON", default = "")]
    psp_routing_json: String,

    #[envconfig(from = "WEBHOOK_ALLOWED_ORIGINS", default = "")]
    webhook_allowed_origins: String,

    #[envconfig(from = "OPERATOR_TOKEN", default = "")]
    operator_token: String,

    #[envconfig(from = "OPERATOR_TOKENS", default = "")]
    operator_tokens: String,

    #[envconfig(from = "PAYMENT_FEE_BPS", default = "0")]
    payment_fee_bps: i32,
}

impl ApiConfig {
    pub fn provider_routing(&self) -> anyhow::Result<ProviderRouting> {
        ProviderRouting::from_json(&self.psp_routing_json, |name| std::env::var(name).ok())
    }

    pub fn idempotency_encryption_key(&self) -> anyhow::Result<[u8; 32]> {
        decode_encryption_key(&self.idempotency_encryption_key)
    }

    pub fn previous_encryption_keys(&self) -> anyhow::Result<Vec<[u8; 32]>> {
        decode_encryption_key_list(&self.idempotency_encryption_key_previous)
    }

    pub fn checkout_base_url(&self) -> anyhow::Result<&str> {
        let base = self.checkout_base_url.trim().trim_end_matches('/');
        let uri: Uri = base.parse().context("invalid CHECKOUT_BASE_URL")?;
        ensure!(
            matches!(uri.scheme_str(), Some("http" | "https"))
                && uri
                    .authority()
                    .is_some_and(|authority| !authority.as_str().contains('@'))
                && uri.query().is_none()
                && !base.contains('#'),
            "CHECKOUT_BASE_URL requires an HTTP(S) URL without credentials, query or fragment"
        );
        Ok(base)
    }

    pub fn cors_origins(&self) -> anyhow::Result<Vec<HeaderValue>> {
        self.cors_allowed_origins
            .split(',')
            .map(str::trim)
            .filter(|origin| !origin.is_empty())
            .map(|origin| {
                validate_origin(origin, "CORS_ALLOWED_ORIGINS")?;
                origin.parse().context("invalid CORS_ALLOWED_ORIGINS entry")
            })
            .collect()
    }

    pub fn webhook_allowed_origins(&self) -> anyhow::Result<Vec<String>> {
        self.webhook_allowed_origins
            .split(',')
            .map(str::trim)
            .filter(|origin| !origin.is_empty())
            .map(|origin| {
                validate_origin(origin, "WEBHOOK_ALLOWED_ORIGINS")?;
                Ok(origin.to_owned())
            })
            .collect()
    }

    pub fn operator_token_hash(&self) -> anyhow::Result<Option<[u8; 32]>> {
        let token = self.operator_token.trim();
        if token.is_empty() {
            return Ok(None);
        }
        ensure!(
            token.len() >= 32 && token.bytes().all(|byte| byte.is_ascii_graphic()),
            "OPERATOR_TOKEN must have at least 32 printable ASCII characters"
        );
        Ok(Some(Sha256::digest(token.as_bytes()).into()))
    }

    pub fn operator_credentials(&self) -> anyhow::Result<Vec<OperatorCredential>> {
        let mut credentials = Vec::new();
        if let Some(hash) = self.operator_token_hash()? {
            credentials.push(OperatorCredential {
                actor: "operator".to_owned(),
                role: OperatorRole::Admin,
                token_hash: hash,
            });
        }
        for entry in self
            .operator_tokens
            .split(',')
            .map(str::trim)
            .filter(|entry| !entry.is_empty())
        {
            let mut parts = entry.splitn(3, ':');
            let actor = parts.next().unwrap_or_default().trim();
            let role = parts.next().unwrap_or_default().trim();
            let token = parts.next().unwrap_or_default().trim();
            ensure!(
                !actor.is_empty()
                    && actor.len() <= 64
                    && actor
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')),
                "OPERATOR_TOKENS actor must be 1-64 alphanumeric/dash/underscore characters"
            );
            let role = match role.to_ascii_lowercase().as_str() {
                "admin" => OperatorRole::Admin,
                "viewer" => OperatorRole::Viewer,
                _ => anyhow::bail!("OPERATOR_TOKENS role must be admin or viewer"),
            };
            ensure!(
                token.len() >= 32 && token.bytes().all(|byte| byte.is_ascii_graphic()),
                "OPERATOR_TOKENS token must have at least 32 printable ASCII characters"
            );
            let token_hash: [u8; 32] = Sha256::digest(token.as_bytes()).into();
            ensure!(
                !credentials
                    .iter()
                    .any(|existing| existing.token_hash == token_hash),
                "duplicate operator token hash"
            );
            credentials.push(OperatorCredential {
                actor: actor.to_owned(),
                role,
                token_hash,
            });
        }
        Ok(credentials)
    }

    pub fn payment_fee_bps(&self) -> anyhow::Result<i32> {
        ensure!(
            (0..=1000).contains(&self.payment_fee_bps),
            "PAYMENT_FEE_BPS must be between 0 and 1000"
        );
        Ok(self.payment_fee_bps)
    }
}

pub fn decode_encryption_key(value: &str) -> anyhow::Result<[u8; 32]> {
    STANDARD
        .decode(value.trim())
        .ok()
        .and_then(|bytes| bytes.try_into().ok())
        .context("IDEMPOTENCY_ENCRYPTION_KEY must encode exactly 32 bytes in Base64")
}

pub fn decode_encryption_key_list(value: &str) -> anyhow::Result<Vec<[u8; 32]>> {
    value
        .split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(|entry| {
            STANDARD
                .decode(entry)
                .ok()
                .and_then(|bytes| bytes.try_into().ok())
                .context("IDEMPOTENCY_ENCRYPTION_KEY_PREVIOUS entries must encode exactly 32 bytes in Base64")
        })
        .collect()
}

fn validate_origin(origin: &str, name: &str) -> anyhow::Result<()> {
    let uri: Uri = origin
        .parse()
        .with_context(|| format!("invalid {name} entry"))?;
    let authority = uri
        .authority()
        .with_context(|| format!("{name} requires scheme and host"))?;
    let scheme = uri.scheme_str().unwrap_or_default();
    ensure!(
        matches!(scheme, "http" | "https")
            && !authority.as_str().contains(['@', '*'])
            && origin == format!("{scheme}://{authority}"),
        "{name} requires HTTP(S) origins without paths or credentials"
    );
    Ok(())
}
