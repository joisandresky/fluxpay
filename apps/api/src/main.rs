use std::sync::Arc;

use anyhow::Context;
use envconfig::Envconfig;
use fluxpay_api::{config::ApiConfig, graceful, handlers::routes::build_routes, state::AppState};
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv()?;

    let api_config = ApiConfig::init_from_env().context("failed to load config")?;
    let cors_origins = api_config.cors_origins()?;
    let checkout_base_url = api_config.checkout_base_url()?;
    let idempotency_encryption_key = api_config.idempotency_encryption_key()?;
    let provider_routing = api_config.provider_routing()?;

    fluxpay_telemetry::tracer::init(&api_config.app_env, &api_config.log_format)?;

    let db_pool = fluxpay_infra::db::postgres::connect_postgres(&api_config.db_url).await?;
    tracing::info!("successfully connect into database!"); // LOL just realized got wrong message :)

    // tracing::info!("Doing Migration...");
    // fluxpay_infra::db::postgres::migrate(&db_pool).await?;
    // tracing::info!("Migration Done");

    let address = format!("127.0.0.1:{}", api_config.app_port);
    let listener = TcpListener::bind(&address).await?;

    let routes = build_routes(cors_origins.clone());
    let mut state = AppState::new(
        &db_pool,
        &api_config.app_env,
        cors_origins,
        checkout_base_url,
        idempotency_encryption_key,
    );
    state.provider_routing = Arc::new(provider_routing);
    let app = routes.with_state(Arc::new(state));

    tracing::info!("API is running at port {}", api_config.app_port);

    axum::serve(listener, app.into_make_service())
        .with_graceful_shutdown(graceful::shutdown_signal())
        .await?;

    tracing::info!("API is shutting down...");

    db_pool.close().await;

    tracing::info!("API is Stopped");
    Ok(())
}
