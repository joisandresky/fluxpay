use anyhow::Context;
use tracing_subscriber::{EnvFilter, fmt, layer::SubscriberExt, util::SubscriberInitExt};

/// Initialises structured logging once per process.
///
/// Header values are never included by the HTTP trace layer, and SQLx query
/// bindings are not logged at the default filter level.
pub fn init(environment: &str, format: &str) -> anyhow::Result<()> {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(default_filter(environment)));

    let registry = tracing_subscriber::registry().with(filter);

    match format {
        "pretty" => registry
            .with(
                fmt::layer()
                    .with_target(true)
                    .with_ansi(environment != "production"),
            )
            .try_init()
            .context("failed to install pretty tracing subscriber")?,
        _ => registry
            .with(fmt::layer().json().flatten_event(true))
            .try_init()
            .context("failed to install JSON tracing subscriber")?,
    }

    Ok(())
}

fn default_filter(environment: &str) -> &'static str {
    if environment == "production" {
        "info,sqlx=warn"
    } else {
        "info,sqlx=warn,api=debug,worker=debug"
    }
}
