use std::time::Duration;

use fluxpay_telemetry::metrics::metrics;
use reqwest::{Client, StatusCode};

use crate::{
    provider_routing::ProviderRouting,
    repositories::pg_provider_jobs::{ClaimedOperation, OperationReceipt},
};

pub struct ProviderWorker(Client);

impl ProviderWorker {
    pub fn new() -> anyhow::Result<Self> {
        Ok(Self(
            Client::builder()
                .timeout(Duration::from_secs(5))
                .redirect(reqwest::redirect::Policy::none())
                .no_proxy()
                .build()?,
        ))
    }

    pub async fn dispatch(
        &self,
        routing: &ProviderRouting,
        job: &ClaimedOperation,
    ) -> Option<OperationReceipt> {
        let started = std::time::Instant::now();
        let provider = match routing.resolve_operation(&job.provider_id, &job.provider_origin) {
            Some(provider) => provider,
            None => {
                self.record(job, "missing_provider", started);
                return None;
            }
        };
        let operations = format!("{}/operations", provider.base_url);
        let request = if job.inquiry {
            self.0
                .get(format!("{operations}/{}", job.request.operation_id))
        } else {
            self.0.post(operations).json(&job.request.0)
        };
        let response = match request.bearer_auth(provider.service_token()).send().await {
            Ok(response) => response,
            Err(_) => {
                self.record(job, "transport_error", started);
                return None;
            }
        };
        if !matches!(response.status(), StatusCode::OK | StatusCode::CREATED) {
            self.record(job, "non_success_status", started);
            return None;
        }

        let mut body = Vec::new();
        let mut stream = response;
        loop {
            match stream.chunk().await {
                Ok(Some(chunk)) => {
                    if body.len() + chunk.len() > 4096 {
                        self.record(job, "invalid_body", started);
                        return None;
                    }
                    body.extend_from_slice(&chunk);
                }
                Ok(None) => break,
                Err(_) => {
                    self.record(job, "transport_error", started);
                    return None;
                }
            }
        }

        match serde_json::from_slice::<OperationReceipt>(&body) {
            Ok(receipt) => {
                let outcome = match receipt.status.as_str() {
                    "SUCCEEDED" => "success",
                    "PENDING" => "pending",
                    "DECLINED" | "FAILED" => "declined",
                    _ => "unknown",
                };
                self.record(job, outcome, started);
                Some(receipt)
            }
            Err(_) => {
                self.record(job, "invalid_response", started);
                None
            }
        }
    }

    fn record(&self, job: &ClaimedOperation, outcome: &str, started: std::time::Instant) {
        let duration = started.elapsed().as_secs_f64();
        metrics()
            .provider_requests
            .with_label_values(&[&job.provider_id, &job.request.kind, outcome])
            .inc();
        metrics()
            .provider_duration
            .with_label_values(&[&job.provider_id, &job.request.kind])
            .observe(duration);
        tracing::info!(
            provider = %job.provider_id,
            operation_id = %job.request.operation_id,
            kind = %job.request.kind,
            inquiry = job.inquiry,
            outcome,
            duration_ms = (duration * 1000.0).round() as u64,
            "provider operation call completed"
        );
    }
}
