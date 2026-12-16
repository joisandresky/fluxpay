use std::sync::Arc;

use chrono::{Duration, Utc};

use crate::{
    application::{errors::CoreUsecaseError, ports::analytics_repo::AnalyticsRepository},
    domain::analytics::{AnalyticsBucket, AnalyticsSummary, AnalyticsTotals},
};

pub struct AnalyticsUsecase {
    repository: Arc<dyn AnalyticsRepository>,
}

impl AnalyticsUsecase {
    pub fn new(repository: Arc<dyn AnalyticsRepository>) -> Self {
        Self { repository }
    }

    pub async fn summary(
        &self,
        merchant_id: &str,
        from: Option<chrono::DateTime<Utc>>,
        before: Option<chrono::DateTime<Utc>>,
        bucket: Option<&str>,
    ) -> Result<AnalyticsSummary, CoreUsecaseError> {
        let bucket = bucket.unwrap_or("day");
        if bucket != "day" {
            return Err(CoreUsecaseError::InvalidQuery);
        }
        let now = Utc::now();
        let before = before.unwrap_or(now);
        let from = from.unwrap_or_else(|| before - Duration::days(30));
        if from >= before {
            return Err(CoreUsecaseError::InvalidQuery);
        }

        let data = self.repository.summary(merchant_id, from, before).await?;
        Ok(AnalyticsSummary {
            as_of: now,
            from,
            before,
            bucket: bucket.to_owned(),
            totals: AnalyticsTotals::from(data.totals),
            buckets: data
                .buckets
                .into_iter()
                .map(|(bucket_start, counts)| AnalyticsBucket {
                    bucket_start,
                    totals: AnalyticsTotals::from(counts),
                })
                .collect(),
        })
    }
}
