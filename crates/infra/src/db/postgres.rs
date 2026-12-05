use std::time::Duration;

use anyhow::Context;
use sqlx::{PgPool, postgres::PgPoolOptions};

pub async fn connect_postgres(db_url: &str) -> anyhow::Result<PgPool> {
    PgPoolOptions::new()
        .max_connections(8)
        .min_connections(5)
        .acquire_timeout(Duration::from_secs(8))
        .connect(db_url)
        .await
        .context("failed to connect into postgres!")
}

pub async fn migrate(pool: &PgPool) -> anyhow::Result<()> {
    sqlx::migrate!("../../migrations")
        .run(pool)
        .await
        .context("failed to run migrations")?;

    Ok(())
}
