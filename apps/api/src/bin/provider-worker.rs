use std::{env, sync::Arc, time::Duration};

use anyhow::{Context, bail};
use fluxpay_core::domain::payment::PaymentClosure;
use fluxpay_infra::{
    db::postgres::connect_postgres, provider_routing::ProviderRouting,
    provider_worker::ProviderWorker, repositories::pg_provider_jobs::PgProviderJobs,
    worker::InfraWorker,
};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();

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
    let jobs = PgProviderJobs::new(pool.clone());
    let encryption_key = env::var("IDEMPOTENCY_ENCRYPTION_KEY")
        .ok()
        .and_then(|value| fluxpay_api::config::decode_encryption_key(&value).ok());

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

    let infra = InfraWorker::new(pool.clone(), routing.clone(), encryption_key);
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

    let worker = ProviderWorker::new()?;
    let mut last_maintenance = std::time::Instant::now();
    loop {
        while let Some(job) = jobs.claim().await? {
            let receipt = worker.dispatch(&routing, &job).await;
            jobs.finish(&job, receipt).await?;
        }
        while infra.process_one_durable().await? {}

        if last_maintenance.elapsed() >= Duration::from_millis(500) {
            infra.enqueue_outbox_jobs().await?;
            if let Err(error) = infra.reconcile_status().await {
                tracing::warn!(error = %error, "status reconciliation failed");
            }
            if let Err(error) = infra.reconcile_reports().await {
                tracing::warn!(error = %error, "report reconciliation failed");
            }
            last_maintenance = std::time::Instant::now();
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}
