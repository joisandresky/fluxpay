use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use ulid::Ulid;

use crate::dto::{Currency, Method, Operation, OperationRequest, ReportOperation};

#[derive(Debug)]
pub(crate) enum StoreError {
    Internal,
    Conflict,
    NotFound,
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Internal => f.write_str("store internal error"),
            Self::Conflict => f.write_str("operation conflict"),
            Self::NotFound => f.write_str("operation not found"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<sqlx::Error> for StoreError {
    fn from(_: sqlx::Error) -> Self {
        Self::Internal
    }
}

pub(crate) struct CreateOptions<'a> {
    pub(crate) forced_status: Option<&'a str>,
    pub(crate) skip_callback: bool,
    pub(crate) duplicate_callback: bool,
}

pub(crate) struct FaultEffect {
    pub(crate) scenario: String,
    pub(crate) delay_ms: Option<i32>,
}

#[derive(sqlx::FromRow)]
pub(crate) struct StoredOperation {
    pub(crate) operation_id: String,
    pub(crate) merchant_ref: String,
    pub(crate) amount: i64,
    pub(crate) provider_ref: String,
    pub(crate) status: String,
    pub(crate) version: i32,
    pub(crate) request_fingerprint: Vec<u8>,
    pub(crate) kind: String,
    pub(crate) method: String,
    pub(crate) authorization_ref: Option<String>,
    pub(crate) related_ref: Option<String>,
    pub(crate) created_at: DateTime<Utc>,
}

impl From<StoredOperation> for Operation {
    fn from(stored: StoredOperation) -> Self {
        Self {
            operation_id: stored.operation_id,
            operation_type: stored.kind,
            merchant_ref: stored.merchant_ref,
            amount: stored.amount,
            currency: Currency::Idr,
            method: stored.method,
            authorization_ref: stored.authorization_ref,
            related_ref: stored.related_ref,
            provider_ref: stored.provider_ref,
            status: stored.status,
            version: stored.version,
        }
    }
}

impl From<StoredOperation> for ReportOperation {
    fn from(stored: StoredOperation) -> Self {
        Self {
            operation_id: stored.operation_id,
            operation_type: stored.kind,
            status: stored.status,
            provider_ref: stored.provider_ref,
            merchant_ref: stored.merchant_ref,
            amount: stored.amount,
            currency: Currency::Idr,
            method: stored.method,
            authorization_ref: stored.authorization_ref,
            related_ref: stored.related_ref,
            version: stored.version,
            created_at: stored.created_at,
        }
    }
}

pub(crate) async fn consume_fault(
    pool: &PgPool,
    operation_id: &str,
) -> Result<Option<FaultEffect>, StoreError> {
    let mut tx = pool.begin().await?;
    let fault: Option<(String, String, Option<i32>, i32)> = sqlx::query_as(
        "SELECT id, scenario, delay_ms, remaining FROM faults
         WHERE operation_id = $1 OR operation_id IS NULL
         ORDER BY (operation_id IS NULL), created_at, id
         LIMIT 1 FOR UPDATE SKIP LOCKED",
    )
    .bind(operation_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((id, scenario, delay_ms, remaining)) = fault else {
        tx.commit().await?;
        return Ok(None);
    };
    if remaining <= 1 {
        sqlx::query("DELETE FROM faults WHERE id = $1")
            .bind(&id)
            .execute(&mut *tx)
            .await?;
    } else {
        sqlx::query("UPDATE faults SET remaining = remaining - 1 WHERE id = $1")
            .bind(&id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(Some(FaultEffect { scenario, delay_ms }))
}

pub(crate) async fn create(
    pool: &PgPool,
    request: &OperationRequest,
    options: CreateOptions<'_>,
) -> Result<(bool, Operation), StoreError> {
    let payload = serde_json::to_vec(request).map_err(|_| StoreError::Internal)?;
    let fingerprint = Sha256::digest(payload);
    let mut tx = pool
        .begin_with("BEGIN ISOLATION LEVEL READ COMMITTED")
        .await?;

    if let Some(reference) = &request.authorization_ref {
        let valid: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM operations WHERE provider_ref = $1
             AND kind = 'AUTHORIZE' AND merchant_ref = $2 AND amount = $3 AND status = 'SUCCEEDED')",
        )
        .bind(reference)
        .bind(&request.merchant_ref)
        .bind(request.amount)
        .fetch_one(&mut *tx)
        .await?;
        if !valid {
            return Err(StoreError::Conflict);
        }
    }

    if let Some(reference) = &request.related_ref {
        let original: Option<(i64, String)> = sqlx::query_as(
            "SELECT amount, merchant_ref FROM operations
             WHERE provider_ref = $1 AND kind IN ('CHARGE', 'CAPTURE')
               AND status = 'SUCCEEDED' FOR UPDATE",
        )
        .bind(reference)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((original_amount, original_merchant)) = original else {
            return Err(StoreError::Conflict);
        };
        if original_merchant != request.merchant_ref {
            return Err(StoreError::Conflict);
        }
        let refunded: i64 = sqlx::query_scalar(
            "SELECT COALESCE(SUM(amount), 0)::bigint FROM operations
             WHERE related_ref = $1 AND kind = 'REFUND' AND status IN ('PENDING', 'SUCCEEDED')",
        )
        .bind(reference)
        .fetch_one(&mut *tx)
        .await?;
        if i128::from(refunded) + i128::from(request.amount) > i128::from(original_amount) {
            return Err(StoreError::Conflict);
        }
    }

    let status = options.forced_status.unwrap_or_else(|| {
        if matches!(request.method, Method::CardTest) {
            "SUCCEEDED"
        } else {
            "PENDING"
        }
    });

    let inserted = sqlx::query(
        "INSERT INTO operations
         (operation_id, merchant_ref, amount, provider_ref, request_fingerprint, kind,
          authorization_ref, related_ref, method, status)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
         ON CONFLICT DO NOTHING",
    )
    .bind(&request.operation_id)
    .bind(&request.merchant_ref)
    .bind(request.amount)
    .bind(Ulid::generate().to_string())
    .bind(&fingerprint[..])
    .bind(request.operation_type.as_str())
    .bind(&request.authorization_ref)
    .bind(&request.related_ref)
    .bind(request.method.as_str())
    .bind(status)
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1;

    let operation = find_operation(&mut tx, &request.operation_id)
        .await?
        .ok_or(StoreError::Conflict)?;
    if operation.request_fingerprint != fingerprint.as_slice() {
        return Err(StoreError::Conflict);
    }

    if inserted && operation.status != "PENDING" && !options.skip_callback {
        sqlx::query(
            "INSERT INTO operation_events (operation_id, event_id, duplicate_count)
             VALUES ($1, $2, $3)",
        )
        .bind(&request.operation_id)
        .bind(Ulid::generate().to_string())
        .bind(i32::from(options.duplicate_callback))
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok((inserted, operation.into()))
}

pub(crate) async fn get(pool: &PgPool, operation_id: &str) -> Result<Operation, StoreError> {
    let mut connection = pool.acquire().await?;
    let operation = find_operation(&mut connection, operation_id)
        .await?
        .ok_or(StoreError::NotFound)?;
    Ok(operation.into())
}

pub(crate) async fn confirm(pool: &PgPool, operation_id: &str) -> Result<Operation, StoreError> {
    let mut tx = pool.begin().await?;
    let changed = sqlx::query(
        "UPDATE operations SET status = 'SUCCEEDED', version = 2
         WHERE operation_id = $1 AND method IN ('VA_TEST', 'QR_TEST') AND status = 'PENDING'",
    )
    .bind(operation_id)
    .execute(&mut *tx)
    .await?;
    let operation = find_operation(&mut tx, operation_id)
        .await?
        .ok_or(StoreError::NotFound)?;
    if operation.method == "CARD_TEST" {
        return Err(StoreError::Conflict);
    }
    if changed.rows_affected() == 1 {
        sqlx::query("INSERT INTO operation_events (operation_id, event_id) VALUES ($1, $2)")
            .bind(operation_id)
            .bind(Ulid::generate().to_string())
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(operation.into())
}

pub(crate) async fn report(
    pool: &PgPool,
    cursor: Option<(DateTime<Utc>, String)>,
    limit: i64,
) -> Result<(Vec<ReportOperation>, bool, Vec<serde_json::Value>), StoreError> {
    let mut connection = pool.acquire().await?;
    let rows: Vec<StoredOperation> = sqlx::query_as(
        "SELECT operation_id, merchant_ref, amount, provider_ref, status, version,
                request_fingerprint, kind, method, authorization_ref, related_ref, created_at
         FROM operations
         WHERE status IN ('SUCCEEDED', 'FAILED', 'DECLINED')
           AND ($1::timestamptz IS NULL OR (created_at, operation_id) > ($1, $2))
         ORDER BY created_at ASC, operation_id ASC
         LIMIT $3",
    )
    .bind(cursor.as_ref().map(|cursor| cursor.0))
    .bind(cursor.as_ref().map(|cursor| cursor.1.as_str()))
    .bind(limit + 1)
    .fetch_all(&mut *connection)
    .await?;
    let has_more = rows.len() as i64 > limit;
    let data: Vec<ReportOperation> = rows
        .into_iter()
        .take(limit as usize)
        .map(ReportOperation::from)
        .collect();

    let totals: Vec<(String, String, String, i64, i64)> = sqlx::query_as(
        "SELECT kind, status, 'IDR'::text, COALESCE(SUM(amount), 0)::bigint, COUNT(*)::bigint
         FROM operations GROUP BY kind, status ORDER BY kind, status",
    )
    .fetch_all(&mut *connection)
    .await?;
    let totals = totals
        .into_iter()
        .map(|(kind, status, currency, total_amount, count)| {
            serde_json::json!({
                "type": kind,
                "status": status,
                "currency": currency,
                "total_amount": total_amount,
                "count": count,
            })
        })
        .collect();
    Ok((data, has_more, totals))
}

pub(crate) async fn record_fault(
    pool: &PgPool,
    scenario: &str,
    operation_id: Option<&str>,
    count: i32,
    delay_ms: Option<i32>,
) -> Result<serde_json::Value, StoreError> {
    let id = Ulid::generate().to_string();
    sqlx::query(
        "INSERT INTO faults (id, scenario, operation_id, remaining, delay_ms)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(&id)
    .bind(scenario)
    .bind(operation_id)
    .bind(count)
    .bind(delay_ms)
    .execute(pool)
    .await?;
    Ok(serde_json::json!({
        "id": id,
        "scenario": scenario,
        "operation_id": operation_id,
        "remaining": count,
        "delay_ms": delay_ms,
    }))
}

pub(crate) async fn pending_callback_events(
    pool: &PgPool,
    limit: i64,
) -> Result<Vec<(String, String, StoredOperation)>, StoreError> {
    let rows: Vec<(
        String,
        String,
        String,
        String,
        i64,
        String,
        String,
        i32,
        String,
        String,
        Option<String>,
        Option<String>,
        DateTime<Utc>,
    )> = sqlx::query_as(
        "SELECT e.operation_id, e.event_id, o.operation_id, o.merchant_ref, o.amount,
                    o.provider_ref, o.status, o.version, o.kind, o.method,
                    o.authorization_ref, o.related_ref, o.created_at
             FROM operation_events e
             JOIN operations o ON o.operation_id = e.operation_id
             WHERE e.delivered_at IS NULL AND e.next_attempt_at <= now()
             ORDER BY e.next_attempt_at, e.operation_id
             LIMIT $1",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(
                operation_id,
                event_id,
                _op_id,
                merchant_ref,
                amount,
                provider_ref,
                status,
                version,
                kind,
                method,
                authorization_ref,
                related_ref,
                created_at,
            )| {
                (
                    operation_id,
                    event_id,
                    StoredOperation {
                        operation_id: _op_id,
                        merchant_ref,
                        amount,
                        provider_ref,
                        status,
                        version,
                        request_fingerprint: Vec::new(),
                        kind,
                        method,
                        authorization_ref,
                        related_ref,
                        created_at,
                    },
                )
            },
        )
        .collect())
}

pub(crate) async fn mark_callback_result(
    pool: &PgPool,
    operation_id: &str,
    event_id: &str,
    success: bool,
) -> Result<(), StoreError> {
    let mut tx = pool.begin().await?;
    if success {
        let duplicate: Option<i32> = sqlx::query_scalar(
            "SELECT duplicate_count FROM operation_events WHERE operation_id = $1 FOR UPDATE",
        )
        .bind(operation_id)
        .fetch_optional(&mut *tx)
        .await?;
        if duplicate.unwrap_or(0) > 0 {
            sqlx::query(
                "UPDATE operation_events
                 SET attempts = attempts + 1, duplicate_count = duplicate_count - 1,
                     next_attempt_at = now(), last_error = NULL
                 WHERE operation_id = $1",
            )
            .bind(operation_id)
            .execute(&mut *tx)
            .await?;
        } else {
            sqlx::query(
                "UPDATE operation_events
                 SET attempts = attempts + 1, delivered_at = now(), last_error = NULL
                 WHERE operation_id = $1",
            )
            .bind(operation_id)
            .execute(&mut *tx)
            .await?;
        }
    } else {
        sqlx::query(
            "UPDATE operation_events
             SET attempts = attempts + 1,
                 next_attempt_at = now() + make_interval(secs => least(60, power(2, least(attempts, 6)))),
                 last_error = $2
             WHERE operation_id = $1",
        )
        .bind(operation_id)
        .bind(format!("callback delivery failed for event {event_id}"))
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn find_operation(
    connection: &mut sqlx::PgConnection,
    operation_id: &str,
) -> Result<Option<StoredOperation>, sqlx::Error> {
    sqlx::query_as(
        "SELECT operation_id, merchant_ref, amount, provider_ref, status, version,
                request_fingerprint, kind, authorization_ref, related_ref, method, created_at
         FROM operations WHERE operation_id = $1",
    )
    .bind(operation_id)
    .fetch_optional(connection)
    .await
}
