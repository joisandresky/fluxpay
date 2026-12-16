use std::time::Duration;

use chrono::Utc;
use reqwest::Client;
use ring::hmac;
use serde::Serialize;
use sqlx::PgPool;

use crate::store;

#[derive(Serialize)]
struct CallbackEnvelope<'a> {
    id: &'a str,
    provider_id: &'a str,
    operation_id: &'a str,
    #[serde(rename = "type")]
    operation_type: &'a str,
    merchant_ref: &'a str,
    amount: i64,
    currency: &'static str,
    method: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    authorization_ref: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    related_ref: Option<&'a str>,
    status: &'a str,
    provider_ref: &'a str,
    version: i32,
    created_at: chrono::DateTime<Utc>,
}

pub async fn deliver_pending_callbacks(
    pool: &PgPool,
    target_url: &str,
    provider_id: &str,
    secret: &str,
) -> anyhow::Result<usize> {
    let client = Client::builder()
        .timeout(Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .build()?;
    let events = store::pending_callback_events(pool, 20).await?;
    let mut delivered = 0;
    for (operation_id, event_id, operation) in events {
        let envelope = CallbackEnvelope {
            id: &event_id,
            provider_id,
            operation_id: &operation.operation_id,
            operation_type: &operation.kind,
            merchant_ref: &operation.merchant_ref,
            amount: operation.amount,
            currency: "IDR",
            method: &operation.method,
            authorization_ref: operation.authorization_ref.as_deref(),
            related_ref: operation.related_ref.as_deref(),
            status: &operation.status,
            provider_ref: &operation.provider_ref,
            version: operation.version,
            created_at: operation.created_at,
        };
        let body = serde_json::to_vec(&envelope)?;
        let timestamp = Utc::now().timestamp();
        let signature = sign(secret, timestamp, &body);
        let response = client
            .post(target_url)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .header("X-PSP-Event-Id", &event_id)
            .header("X-PSP-Timestamp", timestamp.to_string())
            .header("X-PSP-Signature", format!("v1={signature}"))
            .body(body)
            .send()
            .await;
        let success = response
            .as_ref()
            .map(|response| response.status().is_success())
            .unwrap_or(false);
        store::mark_callback_result(pool, &operation_id, &event_id, success).await?;
        if success {
            delivered += 1;
        }
    }
    Ok(delivered)
}

fn sign(secret: &str, timestamp: i64, body: &[u8]) -> String {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    let mut message = format!("{timestamp}.").into_bytes();
    message.extend_from_slice(body);
    hmac::sign(&key, &message)
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
