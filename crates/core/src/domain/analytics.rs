use chrono::{DateTime, Utc};
use serde::Serialize;

#[derive(Clone, Copy, Default)]
pub struct AnalyticsCounts {
    pub intents: i64,
    pub succeeded: i64,
    pub unresolved: i64,
    pub volume: i64,
    pub succeeded_volume: i64,
}

impl AnalyticsCounts {
    pub fn success_rate(&self) -> Option<f64> {
        if self.intents <= 0 {
            return None;
        }
        let ratio = self.succeeded as f64 / self.intents as f64;
        Some((ratio * 10_000.0).round() / 10_000.0)
    }
}

#[derive(Serialize)]
pub struct AnalyticsTotals {
    pub intents: i64,
    pub succeeded: i64,
    pub unresolved: i64,
    pub volume: i64,
    pub succeeded_volume: i64,
    pub success_rate: Option<f64>,
}

impl From<AnalyticsCounts> for AnalyticsTotals {
    fn from(counts: AnalyticsCounts) -> Self {
        Self {
            intents: counts.intents,
            succeeded: counts.succeeded,
            unresolved: counts.unresolved,
            volume: counts.volume,
            succeeded_volume: counts.succeeded_volume,
            success_rate: counts.success_rate(),
        }
    }
}

#[derive(Serialize)]
pub struct AnalyticsBucket {
    pub bucket_start: DateTime<Utc>,
    #[serde(flatten)]
    pub totals: AnalyticsTotals,
}

#[derive(Serialize)]
pub struct AnalyticsSummary {
    pub as_of: DateTime<Utc>,
    pub from: DateTime<Utc>,
    pub before: DateTime<Utc>,
    pub bucket: String,
    pub totals: AnalyticsTotals,
    pub buckets: Vec<AnalyticsBucket>,
}

pub struct AnalyticsData {
    pub totals: AnalyticsCounts,
    pub buckets: Vec<(DateTime<Utc>, AnalyticsCounts)>,
}
