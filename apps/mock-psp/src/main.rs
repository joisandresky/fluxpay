use std::{env, net::Ipv4Addr};

use anyhow::Context;
use sqlx::postgres::PgPoolOptions;
use tokio::net::TcpListener;

const MIGRATIONS: sqlx::migrate::Migrator = sqlx::migrate!();

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();

    let database_url = env::var("PSP_DATABASE_URL").context("PSP_DATABASE_URL is required")?;
    let token = env::var("PSP_SERVICE_TOKEN").context("PSP_SERVICE_TOKEN is required")?;
    let port = env::var("PSP_PORT")
        .unwrap_or_else(|_| "8081".to_owned())
        .parse::<u16>()
        .context("PSP_PORT must be a valid port")?;

    let pool = PgPoolOptions::new().connect(&database_url).await?;
    let app = fluxpay_mock_psp::router(pool.clone(), &token)?;
    MIGRATIONS.run(&pool).await?;

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?;
    eprintln!("Mock PSP listening on {}", listener.local_addr()?);
    axum::serve(listener, app).await?;

    Ok(())
}
