use std::sync::OnceLock;

use prometheus::{
    Encoder, Gauge, GaugeVec, Histogram, HistogramOpts, HistogramVec, IntCounterVec, IntGauge,
    IntGaugeVec, Opts, Registry, TextEncoder,
};

fn latency_buckets() -> Vec<f64> {
    vec![
        0.001, 0.0025, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0,
    ]
}

pub struct Metrics {
    registry: Registry,
    pub http_requests: IntCounterVec,
    pub http_request_duration: HistogramVec,
    pub provider_requests: IntCounterVec,
    pub provider_duration: HistogramVec,
    pub jobs_claimed: IntCounterVec,
    pub jobs_finished: IntCounterVec,
    pub queue_depth: IntGaugeVec,
    pub queue_oldest_age: GaugeVec,
    pub inbox_apply_lag: Histogram,
    pub webhook_delivery_lag: Histogram,
    pub reconciliation_unresolved: IntGaugeVec,
    pub reconciliation_oldest_age: GaugeVec,
    pub journal_failures: IntCounterVec,
    pub outbox_unpublished: IntGauge,
    pub outbox_oldest_age: Gauge,
}

impl Metrics {
    fn new() -> Self {
        let registry = Registry::new();

        let http_requests = IntCounterVec::new(
            Opts::new(
                "fluxpay_http_requests_total",
                "HTTP requests by method, route template and status",
            ),
            &["method", "route", "status"],
        )
        .expect("valid http counter");
        let http_request_duration = HistogramVec::new(
            HistogramOpts::new(
                "fluxpay_http_request_duration_seconds",
                "HTTP request latency in seconds",
            )
            .buckets(latency_buckets()),
            &["method", "route"],
        )
        .expect("valid http histogram");
        let provider_requests = IntCounterVec::new(
            Opts::new(
                "fluxpay_provider_requests_total",
                "Provider PSP calls by provider, operation kind and outcome",
            ),
            &["provider", "kind", "outcome"],
        )
        .expect("valid provider counter");
        let provider_duration = HistogramVec::new(
            HistogramOpts::new(
                "fluxpay_provider_request_duration_seconds",
                "Provider PSP call latency in seconds",
            )
            .buckets(latency_buckets()),
            &["provider", "kind"],
        )
        .expect("valid provider histogram");
        let jobs_claimed = IntCounterVec::new(
            Opts::new("fluxpay_jobs_claimed_total", "Jobs claimed by queue"),
            &["queue"],
        )
        .expect("valid claimed counter");
        let jobs_finished = IntCounterVec::new(
            Opts::new(
                "fluxpay_jobs_finished_total",
                "Jobs finished by queue and outcome",
            ),
            &["queue", "outcome"],
        )
        .expect("valid finished counter");
        let queue_depth = IntGaugeVec::new(
            Opts::new(
                "fluxpay_queue_depth",
                "Current durable queue depth by queue and state",
            ),
            &["queue", "state"],
        )
        .expect("valid queue gauge");
        let queue_oldest_age = GaugeVec::new(
            Opts::new(
                "fluxpay_queue_oldest_age_seconds",
                "Age of the oldest ready job in seconds",
            ),
            &["queue"],
        )
        .expect("valid queue age gauge");
        let inbox_apply_lag = Histogram::with_opts(
            HistogramOpts::new(
                "fluxpay_inbox_apply_lag_seconds",
                "Provider inbox received-to-apply lag in seconds",
            )
            .buckets(latency_buckets()),
        )
        .expect("valid inbox lag histogram");
        let webhook_delivery_lag = Histogram::with_opts(
            HistogramOpts::new(
                "fluxpay_webhook_delivery_lag_seconds",
                "Merchant webhook delivery lag in seconds",
            )
            .buckets(latency_buckets()),
        )
        .expect("valid webhook lag histogram");
        let reconciliation_unresolved = IntGaugeVec::new(
            Opts::new(
                "fluxpay_reconciliation_unresolved_operations",
                "Unresolved provider operations by status",
            ),
            &["status"],
        )
        .expect("valid reconciliation gauge");
        let reconciliation_oldest_age = GaugeVec::new(
            Opts::new(
                "fluxpay_reconciliation_unresolved_age_seconds",
                "Age of oldest unresolved provider operation in seconds",
            ),
            &["status"],
        )
        .expect("valid reconciliation age gauge");
        let journal_failures = IntCounterVec::new(
            Opts::new(
                "fluxpay_journal_failures_total",
                "Rejected or failed journal postings by posting kind",
            ),
            &["posting_kind"],
        )
        .expect("valid journal failure counter");
        let outbox_unpublished = IntGauge::new(
            "fluxpay_outbox_unpublished_events",
            "Outbox events waiting for fan-out dispatch",
        )
        .expect("valid outbox gauge");
        let outbox_oldest_age = Gauge::new(
            "fluxpay_outbox_oldest_age_seconds",
            "Age of oldest unpublished outbox event in seconds",
        )
        .expect("valid outbox age gauge");

        for collector in [
            Box::new(http_requests.clone()) as Box<dyn prometheus::core::Collector>,
            Box::new(http_request_duration.clone()),
            Box::new(provider_requests.clone()),
            Box::new(provider_duration.clone()),
            Box::new(jobs_claimed.clone()),
            Box::new(jobs_finished.clone()),
            Box::new(queue_depth.clone()),
            Box::new(queue_oldest_age.clone()),
            Box::new(inbox_apply_lag.clone()),
            Box::new(webhook_delivery_lag.clone()),
            Box::new(reconciliation_unresolved.clone()),
            Box::new(reconciliation_oldest_age.clone()),
            Box::new(journal_failures.clone()),
            Box::new(outbox_unpublished.clone()),
            Box::new(outbox_oldest_age.clone()),
        ] {
            registry
                .register(collector)
                .expect("metric registration is unique");
        }

        Self {
            registry,
            http_requests,
            http_request_duration,
            provider_requests,
            provider_duration,
            jobs_claimed,
            jobs_finished,
            queue_depth,
            queue_oldest_age,
            inbox_apply_lag,
            webhook_delivery_lag,
            reconciliation_unresolved,
            reconciliation_oldest_age,
            journal_failures,
            outbox_unpublished,
            outbox_oldest_age,
        }
    }
}

static METRICS: OnceLock<Metrics> = OnceLock::new();

pub fn metrics() -> &'static Metrics {
    METRICS.get_or_init(Metrics::new)
}

pub fn render() -> String {
    let encoder = TextEncoder::new();
    let metric_families = metrics().registry.gather();
    let mut output = Vec::new();
    if encoder.encode(&metric_families, &mut output).is_err() {
        return String::new();
    }
    String::from_utf8(output).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_bounded_cardinality_prometheus_metrics() {
        metrics()
            .http_requests
            .with_label_values(&["GET", "/health", "200"])
            .inc();
        metrics()
            .http_request_duration
            .with_label_values(&["GET", "/health"])
            .observe(0.004);
        metrics()
            .provider_requests
            .with_label_values(&["psp-a", "CHARGE", "success"])
            .inc();
        metrics()
            .journal_failures
            .with_label_values(&["CAPTURE"])
            .inc();
        let output = render();
        assert!(output.contains("fluxpay_http_requests_total"));
        assert!(output.contains("fluxpay_http_request_duration_seconds_bucket"));
        assert!(output.contains("fluxpay_provider_requests_total"));
        assert!(output.contains("fluxpay_journal_failures_total"));
    }
}
