use std::{env, time::Duration};

use anyhow::{Context, bail};
use fluxpay_infra::{
    db::postgres::connect_postgres, provider_routing::ProviderRouting,
    provider_worker::ProviderWorker, repositories::pg_provider_jobs::PgProviderJobs,
};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();

    let args: Vec<_> = env::args().skip(1).collect();
    if !matches!(args.as_slice(), [command] if command == "run")
        && !matches!(args.as_slice(), [command, _, _] if command == "enqueue")
    {
        bail!("usage: provider-worker run | enqueue <merchant-id> <intent-id>");
    }

    let routing =
        ProviderRouting::from_json(&env::var("PSP_ROUTING_JSON").unwrap_or_default(), |name| {
            env::var(name).ok()
        })?;
    let database_url = env::var("DATABASE_URL").context("DATABASE_URL is required")?;
    let jobs = PgProviderJobs::new(connect_postgres(&database_url).await?);

    if let [_, merchant_id, intent_id] = args.as_slice() {
        let operation_id = jobs
            .enqueue_charge(&routing, merchant_id, intent_id)
            .await?;
        println!("{operation_id}");

        return Ok(());
    }

    let worker = ProviderWorker::new()?;
    loop {
        if let Some(job) = jobs.claim().await? {
            let receipt = worker.dispatch(&routing, &job).await;
            jobs.finish(&job, receipt).await?;
        } else {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }
}
