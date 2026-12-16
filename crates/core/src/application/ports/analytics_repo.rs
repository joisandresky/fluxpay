use chrono::{DateTime, Utc};

use crate::{application::errors::CoreRepositoryError, domain::analytics::AnalyticsData};

#[async_trait::async_trait]
pub trait AnalyticsRepository: Send + Sync {
    async fn summary(
        &self,
        merchant_id: &str,
        from: DateTime<Utc>,
        before: DateTime<Utc>,
    ) -> Result<AnalyticsData, CoreRepositoryError>;
}
