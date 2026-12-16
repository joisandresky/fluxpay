use chrono::{DateTime, Utc};
use fluxpay_core::{
    application::{errors::CoreRepositoryError, ports::analytics_repo::AnalyticsRepository},
    domain::analytics::{AnalyticsCounts, AnalyticsData},
};
use sqlx::PgPool;

use crate::ledger::db_error;

pub struct PgAnalyticsRepository {
    pool: PgPool,
}

impl PgAnalyticsRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait::async_trait]
impl AnalyticsRepository for PgAnalyticsRepository {
    async fn summary(
        &self,
        merchant_id: &str,
        from: DateTime<Utc>,
        before: DateTime<Utc>,
    ) -> Result<AnalyticsData, CoreRepositoryError> {
        let totals: (i64, i64, i64, i64, i64) = sqlx::query_as(
            "SELECT count(*)::bigint,
                    count(*) FILTER (WHERE status = 'SUCCEEDED')::bigint,
                    count(*) FILTER (WHERE status IN ('REQUIRES_PAYMENT', 'PROCESSING', 'AUTHORIZED'))::bigint,
                    COALESCE(SUM(amount), 0)::bigint,
                    COALESCE(SUM(amount) FILTER (WHERE status = 'SUCCEEDED'), 0)::bigint
             FROM payment_intents
             WHERE merchant_id = $1 AND created_at >= $2 AND created_at < $3",
        )
        .bind(merchant_id)
        .bind(from)
        .bind(before)
        .fetch_one(&self.pool)
        .await
        .map_err(db_error)?;

        let buckets: Vec<(DateTime<Utc>, i64, i64, i64, i64, i64)> = sqlx::query_as(
            "SELECT date_trunc('day', created_at AT TIME ZONE 'UTC') AT TIME ZONE 'UTC' AS bucket_start,
                    count(*)::bigint,
                    count(*) FILTER (WHERE status = 'SUCCEEDED')::bigint,
                    count(*) FILTER (WHERE status IN ('REQUIRES_PAYMENT', 'PROCESSING', 'AUTHORIZED'))::bigint,
                    COALESCE(SUM(amount), 0)::bigint,
                    COALESCE(SUM(amount) FILTER (WHERE status = 'SUCCEEDED'), 0)::bigint
             FROM payment_intents
             WHERE merchant_id = $1 AND created_at >= $2 AND created_at < $3
             GROUP BY 1
             ORDER BY 1",
        )
        .bind(merchant_id)
        .bind(from)
        .bind(before)
        .fetch_all(&self.pool)
        .await
        .map_err(db_error)?;

        Ok(AnalyticsData {
            totals: AnalyticsCounts {
                intents: totals.0,
                succeeded: totals.1,
                unresolved: totals.2,
                volume: totals.3,
                succeeded_volume: totals.4,
            },
            buckets: buckets
                .into_iter()
                .map(
                    |(bucket_start, intents, succeeded, unresolved, volume, succeeded_volume)| {
                        (
                            bucket_start,
                            AnalyticsCounts {
                                intents,
                                succeeded,
                                unresolved,
                                volume,
                                succeeded_volume,
                            },
                        )
                    },
                )
                .collect(),
        })
    }
}
