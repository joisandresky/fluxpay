use chrono::Utc;
use fluxpay_core::application::errors::CoreRepositoryError;
use serde_json::{Value, json};
use sqlx::{Postgres, Transaction};
use ulid::Ulid;

use crate::ledger::db_error;

pub struct OutboxEvent {
    pub id: String,
    pub merchant_id: String,
    pub aggregate_type: String,
    pub aggregate_id: String,
    pub aggregate_version: i32,
    pub event_type: String,
    pub payload: Value,
}

pub async fn append_outbox(
    tx: &mut Transaction<'_, Postgres>,
    merchant_id: &str,
    aggregate_type: &str,
    aggregate_id: &str,
    aggregate_version: i32,
    event_type: &str,
    data: Value,
) -> Result<String, CoreRepositoryError> {
    let event_id = Ulid::generate().to_string();
    let created_at = Utc::now();
    let envelope = json!({
        "id": event_id,
        "type": event_type,
        "schema_version": 1,
        "created_at": created_at.to_rfc3339(),
        "merchant_id": merchant_id,
        "aggregate_id": aggregate_id,
        "aggregate_version": aggregate_version,
        "data": data,
    });
    sqlx::query(
        "INSERT INTO outbox_events
         (id, merchant_id, aggregate_type, aggregate_id, aggregate_version, event_type, payload, created_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
         ON CONFLICT (aggregate_id, aggregate_version, event_type) DO NOTHING",
    )
    .bind(&event_id)
    .bind(merchant_id)
    .bind(aggregate_type)
    .bind(aggregate_id)
    .bind(aggregate_version)
    .bind(event_type)
    .bind(envelope)
    .bind(created_at)
    .execute(&mut **tx)
    .await
    .map_err(db_error)?;

    Ok(event_id)
}

pub async fn record_audit(
    tx: &mut Transaction<'_, Postgres>,
    actor_type: &str,
    actor_id: Option<&str>,
    action: &str,
    resource_type: Option<&str>,
    resource_id: Option<&str>,
    reason: Option<&str>,
    metadata: Value,
) -> Result<(), CoreRepositoryError> {
    sqlx::query(
        "INSERT INTO audit_events
         (id, actor_type, actor_id, action, resource_type, resource_id, reason, metadata)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(Ulid::generate().to_string())
    .bind(actor_type)
    .bind(actor_id)
    .bind(action)
    .bind(resource_type)
    .bind(resource_id)
    .bind(reason)
    .bind(metadata)
    .execute(&mut **tx)
    .await
    .map_err(db_error)?;
    Ok(())
}
