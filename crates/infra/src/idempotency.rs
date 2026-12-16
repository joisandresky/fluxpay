use fluxpay_core::application::errors::CoreRepositoryError;
use serde::{Serialize, de::DeserializeOwned};
use sqlx::{Postgres, Transaction};
use ulid::Ulid;

use crate::ledger::db_error;

pub enum IdempotencyClaim<T> {
    Claimed(String),
    Replay(T),
}

pub async fn claim_or_replay<T: DeserializeOwned>(
    tx: &mut Transaction<'_, Postgres>,
    merchant_id: &str,
    operation: &str,
    key: &str,
    fingerprint: &[u8; 32],
) -> Result<IdempotencyClaim<T>, CoreRepositoryError> {
    let record_id = Ulid::generate().to_string();
    let inserted = sqlx::query(
        "INSERT INTO idempotency_records
         (id, merchant_id, operation, key, request_fingerprint)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (merchant_id, operation, key) DO NOTHING",
    )
    .bind(&record_id)
    .bind(merchant_id)
    .bind(operation)
    .bind(key)
    .bind(&fingerprint[..])
    .execute(&mut **tx)
    .await
    .map_err(db_error)?
    .rows_affected()
        == 1;

    if inserted {
        return Ok(IdempotencyClaim::Claimed(record_id));
    }

    let record: (String, Vec<u8>, Option<serde_json::Value>) = sqlx::query_as(
        "SELECT id, request_fingerprint, response_json
         FROM idempotency_records
         WHERE merchant_id = $1 AND operation = $2 AND key = $3",
    )
    .bind(merchant_id)
    .bind(operation)
    .bind(key)
    .fetch_one(&mut **tx)
    .await
    .map_err(db_error)?;

    if record.1.as_slice() != &fingerprint[..] {
        return Err(CoreRepositoryError::IdempotencyConflict);
    }
    let response = record
        .2
        .ok_or(CoreRepositoryError::Unexpected)
        .and_then(|value| {
            serde_json::from_value(value).map_err(|_| CoreRepositoryError::Unexpected)
        })?;
    Ok(IdempotencyClaim::Replay(response))
}

pub async fn store_response<T: Serialize>(
    tx: &mut Transaction<'_, Postgres>,
    record_id: &str,
    status: i32,
    response: &T,
) -> Result<(), CoreRepositoryError> {
    let value = serde_json::to_value(response).map_err(|_| CoreRepositoryError::Unexpected)?;
    sqlx::query(
        "UPDATE idempotency_records SET response_status = $2, response_json = $3 WHERE id = $1",
    )
    .bind(record_id)
    .bind(status)
    .bind(value)
    .execute(&mut **tx)
    .await
    .map_err(db_error)?;
    Ok(())
}
