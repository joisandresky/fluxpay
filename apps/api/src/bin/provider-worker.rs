use std::{env, sync::Arc, time::Duration};

use anyhow::{Context, bail};
use axum::{Router, routing::get};
use fluxpay_core::domain::payment::PaymentClosure;
use fluxpay_infra::{
    db::postgres::connect_postgres, provider_routing::ProviderRouting,
    provider_worker::ProviderWorker, repositories::pg_provider_jobs::PgProviderJobs,
    worker::InfraWorker,
};
use tokio::net::TcpListener;
use tokio::task::JoinSet;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();
    let app_env = env::var("APP_ENV").unwrap_or_else(|_| "local".to_owned());
    let log_format = env::var("LOG_FORMAT").unwrap_or_else(|_| "json".to_owned());
    fluxpay_telemetry::tracer::init_with_service(&app_env, &log_format, "fluxpay-worker")?;

    let args: Vec<_> = env::args().skip(1).collect();
    if !matches!(args.as_slice(), [command] if command == "run" || command == "maintenance" || command == "backfill-captures")
        && !matches!(args.as_slice(), [command, _, _] if matches!(command.as_str(), "enqueue" | "capture" | "void" | "expire"))
    {
        bail!(
            "usage: provider-worker run | maintenance | backfill-captures | <enqueue|capture|void|expire> <merchant-id> <intent-id>"
        );
    }

    let routing = Arc::new(ProviderRouting::from_json(
        &env::var("PSP_ROUTING_JSON").unwrap_or_default(),
        |name| env::var(name).ok(),
    )?);
    let database_url = env::var("DATABASE_URL").context("DATABASE_URL is required")?;
    let pool = connect_postgres(&database_url).await?;
    let jobs = Arc::new(PgProviderJobs::new(pool.clone()));
    let encryption_key = env::var("IDEMPOTENCY_ENCRYPTION_KEY")
        .ok()
        .and_then(|value| fluxpay_api::config::decode_encryption_key(&value).ok());
    let previous_encryption_keys = env::var("IDEMPOTENCY_ENCRYPTION_KEY_PREVIOUS")
        .ok()
        .map(|value| fluxpay_api::config::decode_encryption_key_list(&value))
        .transpose()?
        .unwrap_or_default();

    if let [command, merchant_id, intent_id] = args.as_slice() {
        let operation_id = match command.as_str() {
            "enqueue" => Some(
                jobs.enqueue_payment(&routing, merchant_id, intent_id)
                    .await?,
            ),
            "capture" => Some(jobs.enqueue_capture(merchant_id, intent_id).await?),
            "void" => {
                jobs.close_payment(merchant_id, intent_id, PaymentClosure::Cancel)
                    .await?
            }
            "expire" => {
                jobs.close_payment(merchant_id, intent_id, PaymentClosure::Expire)
                    .await?
            }
            _ => unreachable!(),
        };
        if let Some(id) = operation_id {
            println!("{id}");
        }
        return Ok(());
    }

    let infra = InfraWorker::new_with_keys(
        pool.clone(),
        routing.clone(),
        encryption_key,
        previous_encryption_keys,
    );
    if matches!(args.as_slice(), [command] if command == "backfill-captures") {
        let count = infra.backfill_captures().await?;
        println!("{count}");
        return Ok(());
    }
    if matches!(args.as_slice(), [command] if command == "maintenance") {
        infra.enqueue_outbox_jobs().await?;
        infra.reconcile_status().await?;
        infra.reconcile_reports().await?;
        while infra.process_one_durable().await? {}
        return Ok(());
    }

    if let Ok(port_value) = env::var("WORKER_METRICS_PORT") {
        let port = port_value
            .trim()
            .parse::<u16>()
            .context("WORKER_METRICS_PORT must be a port")?;
        if port != 0 {
            spawn_metrics_server(port).await?;
        }
    }

    let worker = Arc::new(ProviderWorker::new()?);
    let concurrency = env::var("WORKER_CONCURRENCY")
        .ok()
        .and_then(|value| value.trim().parse::<usize>().ok())
        .unwrap_or(4)
        .clamp(1, 32);
    let durable_batch = env::var("WORKER_DURABLE_BATCH")
        .ok()
        .and_then(|value| value.trim().parse::<usize>().ok())
        .unwrap_or(50)
        .clamp(1, 500);
    tracing::info!(concurrency, durable_batch, "provider worker started");
    let mut last_maintenance = std::time::Instant::now();
    let mut last_work = std::time::Instant::now() - Duration::from_secs(2);
    let mut tasks: JoinSet<()> = JoinSet::new();
    loop {
        let mut worked = false;
        while let Some(result) = tasks.try_join_next() {
            if let Err(error) = result {
                tracing::warn!(error = %error, "provider job task failed");
            }
        }
        while tasks.len() < concurrency {
            match jobs.claim().await {
                Ok(Some(job)) => {
                    worked = true;
                    let jobs = jobs.clone();
                    let routing = routing.clone();
                    let worker = worker.clone();
                    tasks.spawn(async move {
                        let receipt = worker.dispatch(&routing, &job).await;
                        if let Err(error) = jobs.finish(&job, receipt).await {
                            tracing::warn!(error = %error, "provider job finish failed");
                        }
                    });
                }
                Ok(None) => break,
                Err(error) => return Err(error.into()),
            }
        }
        for _ in 0..durable_batch {
            if !infra.process_one_durable().await? {
                break;
            }
            worked = true;
        }

        if last_maintenance.elapsed() >= Duration::from_millis(500) {
            infra.enqueue_outbox_jobs().await?;
            if let Err(error) = infra.reconcile_status().await {
                tracing::warn!(error = %error, "status reconciliation failed");
            }
            if let Err(error) = infra.reconcile_reports().await {
                tracing::warn!(error = %error, "report reconciliation failed");
            }
            if let Err(error) = infra.refresh_metrics().await {
                tracing::warn!(error = %error, "metrics refresh failed");
            }
            last_maintenance = std::time::Instant::now();
        }
        // Low-latency polling while work is active; fall back to a quiet idle interval.
        let active = worked || !tasks.is_empty() || last_work.elapsed() < Duration::from_secs(1);
        if worked || !tasks.is_empty() {
            last_work = std::time::Instant::now();
        }
        tokio::time::sleep(Duration::from_millis(if active { 5 } else { 100 })).await;
    }
}

async fn spawn_metrics_server(port: u16) -> anyhow::Result<()> {
    let app = Router::new().route(
        "/metrics",
        get(|| async {
            (
                [(
                    axum::http::header::CONTENT_TYPE,
                    "text/plain; version=0.0.4; charset=utf-8",
                )],
                fluxpay_telemetry::metrics::render(),
            )
        }),
    );
    let host = env::var("WORKER_METRICS_HOST")
        .unwrap_or_else(|_| "127.0.0.1".to_owned())
        .parse::<std::net::IpAddr>()
        .context("WORKER_METRICS_HOST must be an IP address")?;
    let listener = TcpListener::bind((host, port))
        .await
        .with_context(|| format!("failed to bind worker metrics port {port}"))?;
    tracing::info!(port, "worker metrics endpoint listening at /metrics");
    tokio::spawn(async move {
        if let Err(error) = axum::serve(listener, app).await {
            tracing::error!(error = %error, "worker metrics server stopped");
        }
    });
    Ok(())
}
