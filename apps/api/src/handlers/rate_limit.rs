use std::sync::{
    OnceLock,
    atomic::{AtomicU64, Ordering},
};

use sqlx::{PgPool, postgres::PgPoolOptions};

static DISTRIBUTED_LIMIT: OnceLock<Option<u32>> = OnceLock::new();
static DISTRIBUTED_POOL: OnceLock<Option<PgPool>> = OnceLock::new();
static CLEANUP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn distributed_rate_limit_per_minute() -> Option<u32> {
    *DISTRIBUTED_LIMIT.get_or_init(|| {
        std::env::var("API_RATE_LIMIT_DISTRIBUTED_PER_MINUTE")
            .ok()
            .and_then(|value| value.trim().parse::<u32>().ok())
            .filter(|limit| *limit > 0)
    })
}

fn distributed_pool() -> Option<&'static PgPool> {
    DISTRIBUTED_POOL
        .get_or_init(|| {
            let url = std::env::var("DATABASE_URL").ok()?;
            PgPoolOptions::new()
                .max_connections(4)
                .connect_lazy(&url)
                .ok()
        })
        .as_ref()
}

/// PostgreSQL-backed fixed-window limiter shared by all API instances.
pub async fn check_distributed_limit(
    pool: &PgPool,
    bucket_key: &str,
    limit: u32,
) -> Result<bool, sqlx::Error> {
    let count: i32 = sqlx::query_scalar(
        "INSERT INTO rate_limit_windows (bucket_key, window_start, count)
         VALUES ($1, to_timestamp(floor(extract(epoch from clock_timestamp()) / 60) * 60), 1)
         ON CONFLICT (bucket_key, window_start)
         DO UPDATE SET count = rate_limit_windows.count + 1
         RETURNING count",
    )
    .bind(bucket_key)
    .fetch_one(pool)
    .await?;
    if CLEANUP_COUNTER.fetch_add(1, Ordering::Relaxed) % 1024 == 0 {
        let cleanup_pool = pool.clone();
        tokio::spawn(async move {
            let _ = sqlx::query(
                "DELETE FROM rate_limit_windows
                 WHERE window_start < now() - interval '5 minutes'",
            )
            .execute(&cleanup_pool)
            .await;
        });
    }
    Ok(count <= limit as i32)
}

pub async fn check_database_limit(bucket_key: &str) -> Option<bool> {
    let limit = distributed_rate_limit_per_minute()?;
    let pool = distributed_pool()?;
    check_distributed_limit(pool, bucket_key, limit).await.ok()
}
