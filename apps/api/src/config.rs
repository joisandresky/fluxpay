use anyhow::{Context, ensure};
use axum::http::{HeaderValue, Uri};
use envconfig::Envconfig;

#[derive(Debug, Clone, Envconfig)]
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
}

impl ApiConfig {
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
