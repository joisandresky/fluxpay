use std::time::Duration;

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
        let provider = routing.resolve_operation(&job.provider_id, &job.provider_origin)?;
        let operations = format!("{}/operations", provider.base_url);
        let request = if job.inquiry {
            self.0
                .get(format!("{operations}/{}", job.request.operation_id))
        } else {
            self.0.post(operations).json(&job.request.0)
        };
        let mut response = request
            .bearer_auth(provider.service_token())
            .send()
            .await
            .ok()?;
        if !matches!(response.status(), StatusCode::OK | StatusCode::CREATED) {
            return None;
        }

        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.ok()? {
            if body.len() + chunk.len() > 4096 {
                return None;
            }
            body.extend_from_slice(&chunk);
        }

        serde_json::from_slice(&body).ok()
    }
}
