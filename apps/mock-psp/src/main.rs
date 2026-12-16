use std::{env, net::IpAddr, time::Duration};

use anyhow::Context;
use sqlx::postgres::PgPoolOptions;
use tokio::net::TcpListener;

const MIGRATIONS: sqlx::migrate::Migrator = sqlx::migrate!();

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();

    let database_url = env::var("PSP_DATABASE_URL").context("PSP_DATABASE_URL is required")?;
    let token = env::var("PSP_SERVICE_TOKEN").context("PSP_SERVICE_TOKEN is required")?;
    let operator_token = env::var("PSP_OPERATOR_TOKEN")
        .ok()
        .filter(|token| !token.is_empty());
    let bind_host = env::var("PSP_BIND_HOST")
        .unwrap_or_else(|_| "127.0.0.1".to_owned())
        .parse::<IpAddr>()
        .context("PSP_BIND_HOST must be an IP address")?;
    let port = env::var("PSP_PORT")
        .unwrap_or_else(|_| "8081".to_owned())
        .parse::<u16>()
        .context("PSP_PORT must be a valid port")?;

    let pool = PgPoolOptions::new().connect(&database_url).await?;
    let app = fluxpay_mock_psp::router(pool.clone(), &token, operator_token.as_deref())?;
    MIGRATIONS.run(&pool).await?;

    if let (Ok(callback_url), Ok(callback_secret)) = (
        env::var("PSP_CALLBACK_URL"),
        env::var("PSP_CALLBACK_SECRET"),
    ) && !callback_url.is_empty()
        && callback_secret.len() >= 32
    {
        let provider_id = env::var("PSP_PROVIDER_ID").unwrap_or_else(|_| "psp-a".to_owned());
        let callback_pool = pool.clone();
        tokio::spawn(async move {
            loop {
                if let Err(error) = fluxpay_mock_psp::callback::deliver_pending_callbacks(
                    &callback_pool,
                    &callback_url,
                    &provider_id,
                    &callback_secret,
                )
                .await
                {
                    eprintln!("mock PSP callback delivery error: {error}");
                }
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
        });
    }

    let listener = TcpListener::bind((bind_host, port)).await?;
    eprintln!("Mock PSP listening on {}", listener.local_addr()?);
    axum::serve(listener, app).await?;

    Ok(())
}
