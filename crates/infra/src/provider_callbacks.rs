use chrono::Utc;
use fluxpay_core::application::{
    errors::CoreRepositoryError,
    ports::provider_inbox::{InboxAcceptance, ProviderInboxRepository},
};
use ring::hmac;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Postgres, Transaction};
use ulid::Ulid;

use crate::{
    ledger::db_error,
    provider_result::{
        ApplyOutcome, VerifiedResult, apply_verified_result, record_reconciliation_case,
    },
    provider_routing::ProviderRouting,
};

const MAX_BODY_BYTES: usize = 64 * 1024;
const TIMESTAMP_TOLERANCE_SECONDS: i64 = 300;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProviderCallbackEnvelope {
    pub id: String,
    #[serde(default)]
    pub provider_id: Option<String>,
    pub operation_id: String,
    #[serde(rename = "type")]
    pub operation_type: String,
    pub merchant_ref: String,
    pub amount: i64,
    pub currency: String,
    pub method: String,
    #[serde(default)]
    pub authorization_ref: Option<String>,
    #[serde(default)]
    pub related_ref: Option<String>,
    pub status: String,
    pub provider_ref: String,
    pub version: i32,
    #[serde(default)]
    pub created_at: Option<chrono::DateTime<Utc>>,
}

impl ProviderCallbackEnvelope {
    pub fn into_verified(self, provider_id: &str) -> VerifiedResult {
        VerifiedResult {
            provider_id: provider_id.to_owned(),
            operation_id: self.operation_id,
            operation_type: self.operation_type,
            merchant_ref: self.merchant_ref,
            amount: self.amount,
            currency: self.currency,
            method: self.method,
            authorization_ref: self.authorization_ref,
            related_ref: self.related_ref,
            status: self.status,
            provider_ref: self.provider_ref,
            version: self.version,
        }
    }
}

pub struct PgProviderInbox {
    pool: PgPool,
    routing: std::sync::Arc<ProviderRouting>,
}

impl PgProviderInbox {
    pub fn new(pool: PgPool, routing: std::sync::Arc<ProviderRouting>) -> Self {
        Self { pool, routing }
    }
}

#[async_trait::async_trait]
impl ProviderInboxRepository for PgProviderInbox {
    async fn ingest(
        &self,
        provider_id: &str,
        headers: &[(String, String)],
        raw_body: Vec<u8>,
    ) -> Result<InboxAcceptance, CoreRepositoryError> {
        let provider = self
            .routing
            .find_provider(provider_id)
            .ok_or(CoreRepositoryError::UnknownProvider)?;
        let secret = provider
            .webhook_secret()
            .ok_or(CoreRepositoryError::ProviderSignatureInvalid)?;

        if raw_body.is_empty() || raw_body.len() > MAX_BODY_BYTES {
            return Err(CoreRepositoryError::ProviderSignatureInvalid);
        }

        let header = |name: &str| {
            headers
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.as_str())
        };
        let timestamp = header("x-psp-timestamp")
            .and_then(|value| value.parse::<i64>().ok())
            .ok_or(CoreRepositoryError::ProviderSignatureInvalid)?;
        if (Utc::now().timestamp() - timestamp).abs() > TIMESTAMP_TOLERANCE_SECONDS {
            return Err(CoreRepositoryError::ProviderSignatureInvalid);
        }
        let signature = header("x-psp-signature")
            .and_then(|value| value.strip_prefix("v1="))
            .ok_or(CoreRepositoryError::ProviderSignatureInvalid)?;
        verify_signature(secret, timestamp, &raw_body, signature)?;

        let envelope: ProviderCallbackEnvelope = serde_json::from_slice(&raw_body)
            .map_err(|_| CoreRepositoryError::ProviderSignatureInvalid)?;
        if envelope.id.is_empty() || envelope.id.len() > 255 {
            return Err(CoreRepositoryError::ProviderSignatureInvalid);
        }
        if header("x-psp-event-id").is_some_and(|header_id| header_id != envelope.id) {
            return Err(CoreRepositoryError::ProviderSignatureInvalid);
        }
        if envelope
            .provider_id
            .as_deref()
            .is_some_and(|id| id != provider_id)
        {
            return Err(CoreRepositoryError::ProviderSignatureInvalid);
        }

        let payload_hash = Sha256::digest(&raw_body).to_vec();
        let mut tx = self.pool.begin().await.map_err(db_error)?;

        let existing: Option<(Vec<u8>, String)> = sqlx::query_as(
            "SELECT payload_hash, status FROM inbox_events
             WHERE provider_id = $1 AND event_id = $2 FOR UPDATE",
        )
        .bind(provider_id)
        .bind(&envelope.id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_error)?;

        if let Some((original_hash, _status)) = existing {
            if original_hash == payload_hash {
                tx.commit().await.map_err(db_error)?;
                return Ok(InboxAcceptance::Duplicate);
            }
            sqlx::query(
                "INSERT INTO inbox_conflicts
                 (id, provider_id, event_id, payload_hash, raw_payload, original_hash, reason)
                 VALUES ($1, $2, $3, $4, $5, $6, 'conflicting payload for existing provider event id')
                 ON CONFLICT (provider_id, event_id, payload_hash) DO NOTHING",
            )
            .bind(Ulid::generate().to_string())
            .bind(provider_id)
            .bind(&envelope.id)
            .bind(&payload_hash)
            .bind(&raw_body)
            .bind(&original_hash)
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
            record_reconciliation_case(
                &mut tx,
                &format!("inbox_conflict:{provider_id}:{}", envelope.id),
                "PROVIDER_EVENT_CONFLICT",
                "HIGH",
                Some(provider_id),
                None,
                Some("provider_event"),
                Some(&envelope.id),
                serde_json::json!({
                    "provider_id": provider_id,
                    "event_id": envelope.id,
                    "payload_hash": hex_encode(&payload_hash),
                    "original_hash": hex_encode(&original_hash),
                }),
            )
            .await?;
            tx.commit().await.map_err(db_error)?;
            return Ok(InboxAcceptance::Quarantined);
        }

        let inbox_id = Ulid::generate().to_string();
        sqlx::query(
            "INSERT INTO inbox_events (id, provider_id, event_id, payload_hash, raw_payload, status)
             VALUES ($1, $2, $3, $4, $5, 'RECEIVED')",
        )
        .bind(&inbox_id)
        .bind(provider_id)
        .bind(&envelope.id)
        .bind(&payload_hash)
        .bind(&raw_body)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;

        sqlx::query(
            "INSERT INTO jobs (id, kind, logical_id, state, available_at)
             VALUES ($1, 'APPLY_INBOX_EVENT', $2, 'READY', now())
             ON CONFLICT (kind, logical_id) DO NOTHING",
        )
        .bind(Ulid::generate().to_string())
        .bind(&inbox_id)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;

        tx.commit().await.map_err(db_error)?;
        Ok(InboxAcceptance::Accepted)
    }
}

pub async fn process_inbox_event(
    tx: &mut Transaction<'_, Postgres>,
    inbox_id: &str,
) -> Result<ApplyOutcome, CoreRepositoryError> {
    let row: Option<(String, String, Vec<u8>, String)> = sqlx::query_as(
        "SELECT provider_id, event_id, raw_payload, status
         FROM inbox_events WHERE id = $1 FOR UPDATE",
    )
    .bind(inbox_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db_error)?;
    let Some((provider_id, event_id, raw_payload, status)) = row else {
        return Err(CoreRepositoryError::Unexpected);
    };
    if status != "RECEIVED" {
        return Ok(ApplyOutcome::Duplicate);
    }

    let envelope: ProviderCallbackEnvelope = serde_json::from_slice(&raw_payload)
        .map_err(|_| CoreRepositoryError::ProviderSignatureInvalid)?;
    if envelope.id != event_id {
        sqlx::query(
            "UPDATE inbox_events SET status = 'QUARANTINED', processed_at = now() WHERE id = $1",
        )
        .bind(inbox_id)
        .execute(&mut **tx)
        .await
        .map_err(db_error)?;
        return Ok(ApplyOutcome::Quarantined);
    }

    let operation_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM provider_operations WHERE id = $1 AND provider_id = $2)",
    )
    .bind(&envelope.operation_id)
    .bind(&provider_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db_error)?;
    if !operation_exists {
        record_reconciliation_case(
            tx,
            &format!(
                "inbox_unknown_operation:{provider_id}:{}",
                envelope.operation_id
            ),
            "UNKNOWN_PROVIDER_OPERATION",
            "HIGH",
            Some(&provider_id),
            Some(&envelope.merchant_ref),
            Some("provider_operation"),
            Some(&envelope.operation_id),
            serde_json::json!({"event_id": event_id, "payload": envelope}),
        )
        .await?;
        sqlx::query(
            "UPDATE inbox_events SET status = 'QUARANTINED', processed_at = now() WHERE id = $1",
        )
        .bind(inbox_id)
        .execute(&mut **tx)
        .await
        .map_err(db_error)?;
        return Ok(ApplyOutcome::Quarantined);
    }

    let verified = envelope.into_verified(&provider_id);
    let outcome = apply_verified_result(tx, &verified).await?;
    let inbox_status = match outcome {
        ApplyOutcome::Quarantined => "QUARANTINED",
        _ => "APPLIED",
    };
    sqlx::query("UPDATE inbox_events SET status = $2, processed_at = now() WHERE id = $1")
        .bind(inbox_id)
        .bind(inbox_status)
        .execute(&mut **tx)
        .await
        .map_err(db_error)?;
    Ok(outcome)
}

pub fn verify_signature(
    secret: &str,
    timestamp: i64,
    body: &[u8],
    signature_hex: &str,
) -> Result<(), CoreRepositoryError> {
    let decoded = hex_decode(signature_hex).ok_or(CoreRepositoryError::ProviderSignatureInvalid)?;
    if decoded.len() != 32 {
        return Err(CoreRepositoryError::ProviderSignatureInvalid);
    }
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    let mut message = format!("{timestamp}.").into_bytes();
    message.extend_from_slice(body);
    hmac::verify(&key, &message, &decoded)
        .map_err(|_| CoreRepositoryError::ProviderSignatureInvalid)
}

pub fn sign_callback(secret: &str, timestamp: i64, body: &[u8]) -> String {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    let message = format!("{timestamp}.").into_bytes();
    let mut input = Vec::with_capacity(message.len() + body.len());
    input.extend_from_slice(&message);
    input.extend_from_slice(body);
    hex_encode(hmac::sign(&key, &input).as_ref())
}

pub fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn hex_decode(value: &str) -> Option<Vec<u8>> {
    if value.len() % 2 != 0 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    (0..value.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&value[index..index + 2], 16).ok())
        .collect()
}
