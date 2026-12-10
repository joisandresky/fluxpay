use anyhow::{Context, ensure};
use axum::http::{HeaderValue, Uri};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use envconfig::Envconfig;
use fluxpay_infra::provider_routing::ProviderRouting;

#[derive(Clone, Envconfig)]
pub struct ApiConfig {
    #[envconfig(from = "APP_ENV", default = "local")]
    pub app_env: String,

    #[envconfig(from = "APP_PORT", default = "8080")]
    pub app_port: u16,

    #[envconfig(from = "LOG_FORMAT", default = "json")]
    pub log_format: String,

    #[envconfig(from = "DATABASE_URL")]
    pub db_url: String,

    #[envconfig(from = "CORS_ALLOWED_ORIGINS", default = "")]
    cors_allowed_origins: String,

    #[envconfig(from = "CHECKOUT_BASE_URL", default = "http://localhost:3000")]
    checkout_base_url: String,

    #[envconfig(from = "IDEMPOTENCY_ENCRYPTION_KEY")]
    idempotency_encryption_key: String,

    #[envconfig(from = "PSP_ROUTING_JSON", default = "")]
    psp_routing_json: String,
}

impl ApiConfig {
    pub fn provider_routing(&self) -> anyhow::Result<ProviderRouting> {
        ProviderRouting::from_json(&self.psp_routing_json, |name| std::env::var(name).ok())
    }

    pub fn idempotency_encryption_key(&self) -> anyhow::Result<[u8; 32]> {
        STANDARD
            .decode(self.idempotency_encryption_key.trim())
            .ok()
            .and_then(|bytes| bytes.try_into().ok())
            .context("IDEMPOTENCY_ENCRYPTION_KEY must encode exactly 32 bytes in Base64")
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
                let uri: Uri = origin
                    .parse()
                    .context("invalid CORS_ALLOWED_ORIGINS entry")?;
                let authority = uri
                    .authority()
                    .context("CORS_ALLOWED_ORIGINS requires scheme and host")?;
                let scheme = uri.scheme_str().unwrap_or_default();
                ensure!(
                    matches!(scheme, "http" | "https")
                        && !authority.as_str().contains(['@', '*'])
                        && origin == format!("{scheme}://{authority}"),
                    "CORS_ALLOWED_ORIGINS requires HTTP(S) origins without paths or credentials"
                );

                origin.parse().context("invalid CORS_ALLOWED_ORIGINS entry")
            })
            .collect()
    }
}
