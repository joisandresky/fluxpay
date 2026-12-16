use std::{collections::HashMap, sync::Arc, time::Duration};

use chrono::{DateTime, Utc};
use fluxpay_core::application::errors::CoreRepositoryError;
use fluxpay_telemetry::metrics::metrics;
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Transaction};
use ulid::Ulid;

use crate::{
    events::append_outbox,
    ledger::{
        Direction, PostingLine, clearing_account, db_error, ensure_merchant_accounts, post_journal,
    },
    provider_callbacks::{process_inbox_event, sign_callback},
    provider_result::{
        ApplyOutcome, VerifiedResult, apply_verified_result, record_reconciliation_case,
    },
    provider_routing::{ProviderConfig, ProviderRouting},
    repositories::pg_provider_jobs::{
        OperationOwner, OperationReceipt, OperationRequest, PgProviderJobs,
    },
    security::secret_cipher::SecretCipher,
    webhook_security::resolve_webhook_target,
};

#[derive(sqlx::FromRow, Debug, Clone)]
pub struct ClaimedDurableJob {
    pub id: String,
    pub kind: String,
    pub logical_id: String,
    pub lease_token: String,
    pub attempts: i32,
}

pub enum DurableOutcome {
    Done,
    Retry(String),
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ProviderReportOperation {
    pub operation_id: String,
    #[serde(rename = "type")]
    pub operation_type: String,
    pub status: String,
    pub provider_ref: String,
    pub merchant_ref: String,
    pub amount: i64,
    pub currency: String,
    pub method: String,
    #[serde(default)]
    pub authorization_ref: Option<String>,
    #[serde(default)]
    pub related_ref: Option<String>,
    pub version: i32,
    #[serde(default)]
    pub created_at: Option<DateTime<Utc>>,
}

#[derive(Deserialize)]
struct ReportResponse {
    data: Vec<ProviderReportOperation>,
    next_cursor: Option<String>,
}

pub struct InfraWorker {
    pool: PgPool,
    routing: Arc<ProviderRouting>,
    cipher: Option<SecretCipher>,
    client: Client,
    allow_private_webhook_addresses: bool,
}

impl InfraWorker {
    pub fn new(
        pool: PgPool,
        routing: Arc<ProviderRouting>,
        encryption_key: Option<[u8; 32]>,
    ) -> Self {
        Self::new_with_keys(pool, routing, encryption_key, Vec::new())
    }

    pub fn new_with_keys(
        pool: PgPool,
        routing: Arc<ProviderRouting>,
        encryption_key: Option<[u8; 32]>,
        previous_encryption_keys: Vec<[u8; 32]>,
    ) -> Self {
        let allow_private_webhook_addresses = std::env::var("WEBHOOK_ALLOW_PRIVATE_ADDRESSES")
            .map(|value| {
                !matches!(
                    value.trim().to_ascii_lowercase().as_str(),
                    "false" | "0" | "no"
                )
            })
            .unwrap_or(true);
        Self {
            pool,
            routing,
            cipher: encryption_key
                .map(|key| SecretCipher::new_with_previous(key, &previous_encryption_keys)),
            client: Client::builder()
                .timeout(Duration::from_secs(5))
                .redirect(reqwest::redirect::Policy::none())
                .no_proxy()
                .build()
                .expect("worker HTTP client config is valid"),
            allow_private_webhook_addresses,
        }
    }

    pub async fn claim_durable(&self) -> Result<Option<ClaimedDurableJob>, CoreRepositoryError> {
        sqlx::query_as::<_, ClaimedDurableJob>(
            "WITH expired AS (
                SELECT id, attempts FROM jobs
                WHERE state = 'LEASED' AND lease_until <= now()
                ORDER BY lease_until, id
                LIMIT 1 FOR UPDATE SKIP LOCKED
             ),
             ready AS (
                SELECT id, attempts FROM jobs
                WHERE state IN ('READY', 'RETRY_WAIT') AND available_at <= now()
                ORDER BY available_at, id
                LIMIT 1 FOR UPDATE SKIP LOCKED
             ),
             picked AS (
                SELECT id, attempts, 0 AS priority FROM expired
                UNION ALL
                SELECT id, attempts, 1 AS priority FROM ready
                ORDER BY priority
                LIMIT 1
             )
             UPDATE jobs AS job
             SET state = 'LEASED', lease_token = $1,
                 lease_until = clock_timestamp() + interval '30 seconds',
                 attempts = picked.attempts + 1, updated_at = now()
             FROM picked
             WHERE job.id = picked.id
             RETURNING job.id, job.kind, job.logical_id, job.lease_token, job.attempts",
        )
        .bind(Ulid::generate().to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(db_error)
        .map(|job| {
            if job.is_some() {
                metrics().jobs_claimed.with_label_values(&["durable"]).inc();
            }
            job
        })
    }

    pub async fn finish_durable(
        &self,
        job: &ClaimedDurableJob,
        outcome: DurableOutcome,
    ) -> Result<bool, CoreRepositoryError> {
        let (updated, outcome_label) = match outcome {
            DurableOutcome::Done => {
                let updated = sqlx::query(
                    "UPDATE jobs
                     SET state = 'DONE', lease_token = NULL, lease_until = NULL,
                         last_error = NULL, updated_at = now()
                     WHERE id = $1 AND lease_token = $2 AND state = 'LEASED' AND lease_until > clock_timestamp()",
                )
                .bind(&job.id)
                .bind(&job.lease_token)
                .execute(&self.pool)
                .await
                .map_err(db_error)?
                .rows_affected()
                    > 0;
                (updated, "done")
            }
            DurableOutcome::Retry(error) => {
                let dead = job.attempts >= 5;
                let updated = sqlx::query(
                    "UPDATE jobs
                     SET state = CASE WHEN $3 THEN 'DEAD' ELSE 'RETRY_WAIT' END,
                         lease_token = NULL, lease_until = NULL,
                         available_at = clock_timestamp() + make_interval(secs => least(60, power(2, $4))),
                         last_error = $5, updated_at = now()
                     WHERE id = $1 AND lease_token = $2 AND state = 'LEASED' AND lease_until > clock_timestamp()",
                )
                .bind(&job.id)
                .bind(&job.lease_token)
                .bind(dead)
                .bind(f64::from(job.attempts))
                .bind(error)
                .execute(&self.pool)
                .await
                .map_err(db_error)?
                .rows_affected()
                    > 0;
                (updated, if dead { "dead" } else { "retry" })
            }
        };
        if updated {
            metrics()
                .jobs_finished
                .with_label_values(&["durable", outcome_label])
                .inc();
        }
        Ok(updated)
    }

    pub async fn process_one_durable(&self) -> anyhow::Result<bool> {
        let Some(job) = self.claim_durable().await? else {
            return Ok(false);
        };
        let started = std::time::Instant::now();
        let outcome = match job.kind.as_str() {
            "APPLY_INBOX_EVENT" => self.apply_inbox(&job).await,
            "OUTBOX_FANOUT" => self.fanout_outbox(&job).await,
            "WEBHOOK_DELIVERY" => self.deliver_webhook(&job).await,
            other => Ok(DurableOutcome::Retry(format!("unknown job kind {other}"))),
        }
        .unwrap_or_else(|error| DurableOutcome::Retry(error.to_string()));
        let outcome_label = match &outcome {
            DurableOutcome::Done => "done",
            DurableOutcome::Retry(_) => "retry",
        };
        let duration = started.elapsed();
        let finished = self.finish_durable(&job, outcome).await?;
        tracing::info!(
            job_id = %job.id,
            kind = %job.kind,
            logical_id = %job.logical_id,
            attempts = job.attempts,
            fenced = !finished,
            duration_ms = duration.as_millis() as u64,
            "durable job processed"
        );
        fluxpay_telemetry::otel::record_job_span(
            &fluxpay_telemetry::otel::new_trace_id(),
            &fluxpay_telemetry::otel::new_span_id(),
            &job.kind,
            &job.logical_id,
            if finished { outcome_label } else { "fenced" },
            duration.as_secs_f64(),
        );
        Ok(true)
    }

    async fn apply_inbox(&self, job: &ClaimedDurableJob) -> anyhow::Result<DurableOutcome> {
        let mut tx = self.pool.begin().await?;
        let received_at: Option<DateTime<Utc>> =
            sqlx::query_scalar("SELECT received_at FROM inbox_events WHERE id = $1")
                .bind(&job.logical_id)
                .fetch_optional(&mut *tx)
                .await?;
        process_inbox_event(&mut tx, &job.logical_id).await?;
        tx.commit().await?;
        if let Some(received_at) = received_at {
            let lag = (Utc::now() - received_at).num_milliseconds().max(0) as f64 / 1000.0;
            metrics().inbox_apply_lag.observe(lag);
        }
        Ok(DurableOutcome::Done)
    }

    async fn fanout_outbox(&self, job: &ClaimedDurableJob) -> anyhow::Result<DurableOutcome> {
        let mut tx = self.pool.begin().await?;
        let event: Option<(String, String, String, Value)> = sqlx::query_as(
            "SELECT merchant_id, event_type, aggregate_id, payload
             FROM outbox_events WHERE id = $1 AND published_at IS NULL FOR UPDATE",
        )
        .bind(&job.logical_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((merchant_id, event_type, _aggregate_id, payload)) = event else {
            tx.commit().await?;
            return Ok(DurableOutcome::Done);
        };

        let endpoints: Vec<(String, String)> = sqlx::query_as(
            "SELECT id, url FROM webhook_endpoints
             WHERE merchant_id = $1 AND deleted_at IS NULL AND enabled
               AND $2 = ANY(event_types)",
        )
        .bind(&merchant_id)
        .bind(&event_type)
        .fetch_all(&mut *tx)
        .await?;

        for (endpoint_id, _url) in endpoints {
            let delivery_id = Ulid::generate().to_string();
            let inserted = sqlx::query(
                "INSERT INTO webhook_deliveries
                 (id, endpoint_id, merchant_id, event_id, event_type, payload)
                 VALUES ($1, $2, $3, $4, $5, $6)
                 ON CONFLICT (endpoint_id, event_id) DO NOTHING",
            )
            .bind(&delivery_id)
            .bind(&endpoint_id)
            .bind(&merchant_id)
            .bind(&job.logical_id)
            .bind(&event_type)
            .bind(&payload)
            .execute(&mut *tx)
            .await?
            .rows_affected()
                == 1;
            if inserted {
                sqlx::query(
                    "INSERT INTO jobs (id, kind, logical_id, state, available_at)
                     VALUES ($1, 'WEBHOOK_DELIVERY', $2, 'READY', now())
                     ON CONFLICT (kind, logical_id) DO NOTHING",
                )
                .bind(Ulid::generate().to_string())
                .bind(&delivery_id)
                .execute(&mut *tx)
                .await?;
            }
        }

        sqlx::query("UPDATE outbox_events SET published_at = now() WHERE id = $1")
            .bind(&job.logical_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(DurableOutcome::Done)
    }

    async fn deliver_webhook(&self, job: &ClaimedDurableJob) -> anyhow::Result<DurableOutcome> {
        #[derive(sqlx::FromRow)]
        struct DeliveryContext {
            endpoint_id: String,
            event_id: String,
            payload: Value,
            attempts: i32,
            status: String,
            created_at: DateTime<Utc>,
            url: String,
            secret_ciphertext: Option<Vec<u8>>,
            enabled: Option<bool>,
            deleted_at: Option<DateTime<Utc>>,
        }
        let context: Option<DeliveryContext> = sqlx::query_as(
            "SELECT d.endpoint_id, d.event_id, d.payload, d.attempts, d.status, d.created_at,
                    e.url, e.secret_ciphertext, e.enabled, e.deleted_at
             FROM webhook_deliveries d
             LEFT JOIN webhook_endpoints e ON e.id = d.endpoint_id
             WHERE d.id = $1",
        )
        .bind(&job.logical_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some(context) = context else {
            return Ok(DurableOutcome::Done);
        };
        if matches!(context.status.as_str(), "SUCCEEDED") {
            return Ok(DurableOutcome::Done);
        }
        if context.enabled != Some(true)
            || context.deleted_at.is_some()
            || context.secret_ciphertext.is_none()
        {
            self.record_delivery_failure(
                &job.logical_id,
                context.attempts + 1,
                "SKIPPED",
                None,
                Some("webhook endpoint is disabled"),
                0,
                "FAILED",
            )
            .await?;
            return Ok(DurableOutcome::Done);
        }

        let Some(cipher) = &self.cipher else {
            return Ok(DurableOutcome::Retry(
                "webhook encryption key is not configured".into(),
            ));
        };
        let secret = cipher.decrypt(&context.endpoint_id, context.secret_ciphertext.unwrap())?;
        let secret = String::from_utf8(secret).map_err(|_| anyhow::anyhow!("invalid secret"))?;
        let body = serde_json::to_vec(&context.payload)?;
        let timestamp = Utc::now().timestamp();
        let signature = sign_callback(&secret, timestamp, &body);
        let (pinned_domain, pinned_address) = match resolve_webhook_target(
            &context.url,
            self.allow_private_webhook_addresses,
        )
        .await
        {
            Ok(target) => target,
            Err(error) => {
                self.record_delivery_failure(
                    &job.logical_id,
                    context.attempts + 1,
                    "PERMANENT_FAILURE",
                    None,
                    Some(&format!("webhook target blocked: {error}")),
                    0,
                    "DEAD",
                )
                .await?;
                return Ok(DurableOutcome::Done);
            }
        };
        let mut client_builder = Client::builder()
            .timeout(Duration::from_secs(5))
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy();
        if let Some(domain) = pinned_domain {
            client_builder = client_builder.resolve(&domain, pinned_address);
        }
        let delivery_client = client_builder.build()?;
        let started = std::time::Instant::now();
        let response = delivery_client
            .post(&context.url)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .header("FluxPay-Event-Id", &context.event_id)
            .header("FluxPay-Timestamp", timestamp.to_string())
            .header("FluxPay-Signature", format!("v1={signature}"))
            .body(body)
            .send()
            .await;
        let duration_ms = i32::try_from(started.elapsed().as_millis()).unwrap_or(i32::MAX);

        match response {
            Ok(response) => {
                let code = response.status().as_u16() as i32;
                if response.status().is_success() {
                    self.record_delivery_failure(
                        &job.logical_id,
                        context.attempts + 1,
                        "DELIVERED",
                        Some(code),
                        None,
                        duration_ms,
                        "SUCCEEDED",
                    )
                    .await?;
                    let lag =
                        (Utc::now() - context.created_at).num_milliseconds().max(0) as f64 / 1000.0;
                    metrics().webhook_delivery_lag.observe(lag);
                    return Ok(DurableOutcome::Done);
                }
                let retryable = response.status() == StatusCode::REQUEST_TIMEOUT
                    || response.status() == StatusCode::TOO_MANY_REQUESTS
                    || response.status().is_server_error();
                let error = format!("receiver returned HTTP {code}");
                if retryable && job.attempts < 5 {
                    self.record_delivery_failure(
                        &job.logical_id,
                        context.attempts + 1,
                        "RETRYABLE",
                        Some(code),
                        Some(&error),
                        duration_ms,
                        "PENDING",
                    )
                    .await?;
                    return Ok(DurableOutcome::Retry(error));
                }
                self.record_delivery_failure(
                    &job.logical_id,
                    context.attempts + 1,
                    "PERMANENT_FAILURE",
                    Some(code),
                    Some(&error),
                    duration_ms,
                    "DEAD",
                )
                .await?;
                Ok(DurableOutcome::Done)
            }
            Err(error) => {
                let message = format!("webhook request failed: {error}");
                if job.attempts < 5 {
                    self.record_delivery_failure(
                        &job.logical_id,
                        context.attempts + 1,
                        "RETRYABLE",
                        None,
                        Some(&message),
                        duration_ms,
                        "PENDING",
                    )
                    .await?;
                    return Ok(DurableOutcome::Retry(message));
                }
                self.record_delivery_failure(
                    &job.logical_id,
                    context.attempts + 1,
                    "PERMANENT_FAILURE",
                    None,
                    Some(&message),
                    duration_ms,
                    "DEAD",
                )
                .await?;
                Ok(DurableOutcome::Done)
            }
        }
    }

    async fn record_delivery_failure(
        &self,
        delivery_id: &str,
        attempt_no: i32,
        outcome: &str,
        status_code: Option<i32>,
        error: Option<&str>,
        duration_ms: i32,
        delivery_status: &str,
    ) -> anyhow::Result<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "INSERT INTO webhook_delivery_attempts
             (id, delivery_id, attempt_no, outcome, status_code, error, duration_ms)
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(Ulid::generate().to_string())
        .bind(delivery_id)
        .bind(attempt_no)
        .bind(outcome)
        .bind(status_code)
        .bind(error)
        .bind(duration_ms)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE webhook_deliveries
             SET attempts = attempts + 1, last_status_code = $2, last_error = $3,
                 status = $4, updated_at = now(),
                 delivered_at = CASE WHEN $4 = 'SUCCEEDED' THEN now() ELSE delivered_at END
             WHERE id = $1",
        )
        .bind(delivery_id)
        .bind(status_code)
        .bind(error)
        .bind(delivery_status)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn enqueue_outbox_jobs(&self) -> Result<(), CoreRepositoryError> {
        sqlx::query(
            "INSERT INTO jobs (id, kind, logical_id, state, available_at)
             SELECT gen_random_uuid()::text, 'OUTBOX_FANOUT', id, 'READY', now()
             FROM (
                SELECT id FROM outbox_events
                WHERE published_at IS NULL
                ORDER BY created_at, id
                LIMIT 500
             ) pending
             ON CONFLICT (kind, logical_id) DO NOTHING",
        )
        .execute(&self.pool)
        .await
        .map_err(db_error)?;
        Ok(())
    }

    pub async fn reconcile_status(&self) -> anyhow::Result<usize> {
        let rows: Vec<(String, String, String, Value)> = sqlx::query_as(
            "SELECT id, provider_id, provider_origin, request
             FROM provider_operations
             WHERE status IN ('PENDING', 'UNKNOWN') AND next_check_at <= now()
             ORDER BY next_check_at, id
             LIMIT 50",
        )
        .fetch_all(&self.pool)
        .await?;
        let mut applied = 0;
        for (operation_id, provider_id, _origin, request) in rows {
            let Some(provider) = self.routing.find_provider(&provider_id) else {
                continue;
            };
            let url = format!("{}/operations/{}", provider.base_url, operation_id);
            let response = self
                .client
                .get(url)
                .bearer_auth(provider.service_token())
                .send()
                .await;
            let result: Option<VerifiedResult> = match response {
                Ok(response) if response.status().is_success() => {
                    let text = response.text().await.unwrap_or_default();
                    serde_json::from_str::<OperationReceipt>(&text)
                        .ok()
                        .map(|receipt| receipt.into_verified(&provider_id))
                }
                _ => None,
            };
            if let Some(result) = result {
                let matches = serde_json::from_value::<OperationRequest>(request)
                    .ok()
                    .is_some_and(|request| {
                        result.matches_request(&request) && result.valid_shape(&request)
                    });
                if matches {
                    let mut tx = self.pool.begin().await?;
                    match apply_verified_result(&mut tx, &result).await {
                        Ok(outcome) => {
                            if outcome != ApplyOutcome::Pending {
                                applied += 1;
                            }
                            tx.commit().await?;
                            continue;
                        }
                        Err(_) => {
                            tx.rollback().await?;
                        }
                    }
                }
            }
            sqlx::query(
                "UPDATE provider_operations
                 SET next_check_at = now() + interval '5 seconds'
                 WHERE id = $1 AND status IN ('PENDING', 'UNKNOWN')",
            )
            .bind(&operation_id)
            .execute(&self.pool)
            .await?;
        }
        Ok(applied)
    }

    pub async fn reconcile_reports(&self) -> anyhow::Result<()> {
        let providers: Vec<(String, String, String)> = self
            .routing
            .provider_descriptors()
            .into_iter()
            .filter(|provider| provider.enabled)
            .filter_map(|provider| {
                let config = self.routing.find_provider(&provider.id)?;
                let token = config.service_token();
                (!token.is_empty()).then(|| {
                    (
                        provider.id.clone(),
                        provider.base_url.clone(),
                        token.to_owned(),
                    )
                })
            })
            .collect();

        for (provider_id, base_url, token) in providers {
            let report = self.fetch_report(&base_url, &token).await?;
            self.reconcile_provider_report(&provider_id, &report)
                .await?;
            self.schedule_settlements(&provider_id, &report).await?;
        }
        self.check_ledger_projections().await?;
        Ok(())
    }

    async fn fetch_report(
        &self,
        base_url: &str,
        token: &str,
    ) -> anyhow::Result<HashMap<String, ProviderReportOperation>> {
        let mut result = HashMap::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut url = format!("{base_url}/reports?limit=100");
            if let Some(cursor) = &cursor {
                url.push_str(&format!("&cursor={cursor}"));
            }
            let response = self
                .client
                .get(url)
                .bearer_auth(token)
                .send()
                .await?
                .error_for_status()?;
            let page: ReportResponse = response.json().await?;
            for operation in page.data {
                result.insert(operation.operation_id.clone(), operation);
            }
            match page.next_cursor {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        Ok(result)
    }

    async fn reconcile_provider_report(
        &self,
        provider_id: &str,
        report: &HashMap<String, ProviderReportOperation>,
    ) -> anyhow::Result<()> {
        let local: Vec<(String, Value, String, Option<String>, Option<i32>)> = sqlx::query_as(
            "SELECT id, request, status, provider_ref, provider_version
             FROM provider_operations WHERE provider_id = $1",
        )
        .bind(provider_id)
        .fetch_all(&self.pool)
        .await?;

        let mut local_ids = std::collections::HashSet::new();
        for (operation_id, request, status, provider_ref, _version) in &local {
            local_ids.insert(operation_id.clone());
            let request = serde_json::from_value::<OperationRequest>(request.clone()).ok();
            let Some(request) = request else { continue };
            if !matches!(status.as_str(), "SUCCEEDED" | "FAILED" | "DECLINED") {
                continue;
            }
            match report.get(operation_id) {
                None => {
                    let mut tx = self.pool.begin().await?;
                    record_reconciliation_case(
                        &mut tx,
                        &format!("report_missing_provider:{provider_id}:{operation_id}"),
                        "PROVIDER_RECORD_MISSING_PROVIDER",
                        "HIGH",
                        Some(provider_id),
                        Some(&request.merchant_ref),
                        Some("provider_operation"),
                        Some(operation_id),
                        json!({"local_status": status, "local_amount": request.amount}),
                    )
                    .await?;
                    tx.commit().await?;
                }
                Some(remote) => {
                    let mismatched = remote.status != *status
                        || remote.amount != request.amount
                        || remote.currency != request.currency
                        || remote.operation_type != request.kind
                        || provider_ref.as_deref() != Some(remote.provider_ref.as_str());
                    if mismatched {
                        let mut tx = self.pool.begin().await?;
                        record_reconciliation_case(
                            &mut tx,
                            &format!("report_mismatch:{provider_id}:{operation_id}"),
                            "PROVIDER_REPORT_MISMATCH",
                            "HIGH",
                            Some(provider_id),
                            Some(&request.merchant_ref),
                            Some("provider_operation"),
                            Some(operation_id),
                            json!({
                                "local": {
                                    "status": status,
                                    "provider_ref": provider_ref,
                                    "amount": request.amount,
                                    "currency": request.currency,
                                    "type": request.kind,
                                },
                                "provider": remote,
                            }),
                        )
                        .await?;
                        tx.commit().await?;
                    }
                }
            }
        }

        for (operation_id, remote) in report {
            if matches!(remote.status.as_str(), "SUCCEEDED" | "FAILED" | "DECLINED")
                && !local_ids.contains(operation_id)
            {
                let mut tx = self.pool.begin().await?;
                record_reconciliation_case(
                    &mut tx,
                    &format!("report_missing_local:{provider_id}:{operation_id}"),
                    "PROVIDER_RECORD_MISSING_LOCALLY",
                    "HIGH",
                    Some(provider_id),
                    Some(&remote.merchant_ref),
                    Some("provider_operation"),
                    Some(operation_id),
                    serde_json::to_value(remote).unwrap_or(Value::Null),
                )
                .await?;
                tx.commit().await?;
            }
        }
        Ok(())
    }

    async fn schedule_settlements(
        &self,
        provider_id: &str,
        report: &HashMap<String, ProviderReportOperation>,
    ) -> anyhow::Result<()> {
        #[derive(sqlx::FromRow)]
        struct Candidate {
            allocation_id: String,
            merchant_id: String,
            provider_id: String,
            gross_amount: i64,
            refunded_before_settlement: i64,
            fee_bps: i32,
            capture_operation_id: String,
            provider_origin: String,
            provider_ref: String,
            routing_version: i64,
            routing_reason: String,
        }
        let candidates: Vec<Candidate> = sqlx::query_as(
            "SELECT a.id AS allocation_id, a.merchant_id, a.provider_id, a.gross_amount,
                    a.refunded_before_settlement, intent.fee_bps,
                    op.id AS capture_operation_id, op.provider_origin, op.provider_ref,
                    op.routing_version, op.routing_reason
             FROM capture_allocations a
             JOIN payment_intents intent ON intent.id = a.payment_intent_id
             JOIN LATERAL (
                SELECT * FROM provider_operations op
                WHERE op.attempt_id = a.attempt_id AND op.status = 'SUCCEEDED'
                  AND op.request->>'type' IN ('CHARGE', 'CAPTURE')
                ORDER BY CASE WHEN op.request->>'type' = 'CAPTURE' THEN 0 ELSE 1 END, op.id DESC
                LIMIT 1
             ) op ON true
             WHERE a.settlement_state = 'PENDING' AND a.pending_reserved = 0
               AND a.provider_id = $1
             ORDER BY a.created_at, a.id",
        )
        .bind(provider_id)
        .fetch_all(&self.pool)
        .await?;

        for candidate in candidates {
            let Some(remote) = report.get(&candidate.capture_operation_id) else {
                continue;
            };
            if remote.status != "SUCCEEDED"
                || remote.provider_ref != candidate.provider_ref
                || remote.amount != candidate.gross_amount
            {
                continue;
            }
            let eligible = candidate.gross_amount - candidate.refunded_before_settlement;
            if eligible <= 0 {
                continue;
            }
            let fee = ((i128::from(eligible) * i128::from(candidate.fee_bps)) / 10_000) as i64;
            let net = eligible - fee;

            let mut tx = self.pool.begin().await?;
            let locked: Option<(String, i64, i64)> = sqlx::query_as(
                "SELECT settlement_state, gross_amount, pending_reserved
                 FROM capture_allocations WHERE id = $1 FOR UPDATE",
            )
            .bind(&candidate.allocation_id)
            .fetch_optional(&mut *tx)
            .await?;
            let Some((state, gross_amount, pending_reserved)) = locked else {
                tx.rollback().await?;
                continue;
            };
            if state != "PENDING" || pending_reserved != 0 || gross_amount != candidate.gross_amount
            {
                tx.rollback().await?;
                continue;
            }

            let settlement_id = Ulid::generate().to_string();
            let operation_id = Ulid::generate().to_string();
            sqlx::query(
                "INSERT INTO settlements
                 (id, merchant_id, provider_id, currency, eligible_amount, fee_bps, fee_amount,
                  net_amount, status)
                 VALUES ($1, $2, $3, 'IDR', $4, $5, $6, $7, 'REQUESTED')",
            )
            .bind(&settlement_id)
            .bind(&candidate.merchant_id)
            .bind(&candidate.provider_id)
            .bind(eligible)
            .bind(candidate.fee_bps)
            .bind(fee)
            .bind(net)
            .execute(&mut *tx)
            .await?;

            let item_inserted = sqlx::query(
                "INSERT INTO settlement_items
                 (id, settlement_id, capture_id, gross_amount, refunded_before_settlement,
                  eligible_amount, fee_amount, net_amount)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
            )
            .bind(Ulid::generate().to_string())
            .bind(&settlement_id)
            .bind(&candidate.allocation_id)
            .bind(candidate.gross_amount)
            .bind(candidate.refunded_before_settlement)
            .bind(eligible)
            .bind(fee)
            .bind(net)
            .execute(&mut *tx)
            .await;
            if item_inserted.is_err() {
                tx.rollback().await?;
                continue;
            }

            let updated = sqlx::query(
                "UPDATE capture_allocations
                 SET settlement_state = 'SETTLEMENT_REQUESTED', settlement_id = $2
                 WHERE id = $1 AND settlement_state = 'PENDING' AND pending_reserved = 0",
            )
            .bind(&candidate.allocation_id)
            .bind(&settlement_id)
            .execute(&mut *tx)
            .await?
            .rows_affected();
            if updated != 1 {
                tx.rollback().await?;
                continue;
            }

            let request = OperationRequest {
                operation_id: operation_id.clone(),
                kind: "SETTLE".into(),
                merchant_ref: candidate.merchant_id.clone(),
                amount: eligible,
                currency: "IDR".into(),
                method: "CARD_TEST".into(),
                authorization_ref: None,
                related_ref: None,
            };
            PgProviderJobs::insert_operation_and_job(
                &mut tx,
                OperationOwner::Settlement(settlement_id.clone()),
                &candidate.provider_id,
                &candidate.provider_origin,
                candidate.routing_version,
                &candidate.routing_reason,
                &request,
            )
            .await?;
            sqlx::query("UPDATE settlements SET provider_operation_id = $2 WHERE id = $1")
                .bind(&settlement_id)
                .bind(&operation_id)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
        }
        Ok(())
    }

    async fn check_ledger_projections(&self) -> anyhow::Result<()> {
        let mismatches: Vec<(String, i64, i64)> = sqlx::query_as(
            "SELECT a.id,
                    COALESCE(bp.balance, 0)::bigint,
                    COALESCE(SUM(CASE
                        WHEN (a.account_type IN ('PSP_CLEARING', 'SANDBOX_CASH') AND e.direction = 'DEBIT')
                          OR (a.account_type NOT IN ('PSP_CLEARING', 'SANDBOX_CASH') AND e.direction = 'CREDIT')
                        THEN e.amount ELSE -e.amount END), 0)::bigint
             FROM ledger_accounts a
             LEFT JOIN balance_projection bp ON bp.account_id = a.id
             LEFT JOIN ledger_entries e ON e.account_id = a.id
             GROUP BY a.id, a.account_type, bp.balance
             HAVING COALESCE(bp.balance, 0) <> COALESCE(SUM(CASE
                        WHEN (a.account_type IN ('PSP_CLEARING', 'SANDBOX_CASH') AND e.direction = 'DEBIT')
                          OR (a.account_type NOT IN ('PSP_CLEARING', 'SANDBOX_CASH') AND e.direction = 'CREDIT')
                        THEN e.amount ELSE -e.amount END), 0)",
        )
        .fetch_all(&self.pool)
        .await?;
        for (account_id, projection, computed) in mismatches {
            let mut tx = self.pool.begin().await?;
            record_reconciliation_case(
                &mut tx,
                &format!("ledger_projection_mismatch:{account_id}"),
                "LEDGER_PROJECTION_MISMATCH",
                "HIGH",
                None,
                None,
                Some("ledger_account"),
                Some(&account_id),
                json!({"projection": projection, "computed": computed}),
            )
            .await?;
            tx.commit().await?;
        }
        Ok(())
    }

    /// Idempotent backfill for captures that predate the ledger milestone.
    pub async fn backfill_captures(&self) -> anyhow::Result<usize> {
        let candidates: Vec<(String, String, i64, String)> = sqlx::query_as(
            "SELECT i.id, i.merchant_id, i.amount, i.currency
             FROM payment_intents i
             LEFT JOIN capture_allocations ca ON ca.payment_intent_id = i.id
             WHERE i.status = 'SUCCEEDED' AND ca.id IS NULL
               AND EXISTS (
                   SELECT 1 FROM payment_attempts pa
                   WHERE pa.payment_intent_id = i.id AND pa.status = 'CAPTURED'
               )
             ORDER BY i.created_at, i.id
             LIMIT 200",
        )
        .fetch_all(&self.pool)
        .await?;
        let mut backfilled = 0;
        for (intent_id, merchant_id, amount, currency) in candidates {
            let mut tx = self.pool.begin().await?;
            let locked: Option<(i32,)> = sqlx::query_as(
                "SELECT version FROM payment_intents WHERE id = $1 AND status = 'SUCCEEDED' FOR UPDATE",
            )
            .bind(&intent_id)
            .fetch_optional(&mut *tx)
            .await?;
            let Some((version,)) = locked else {
                tx.rollback().await?;
                continue;
            };
            let existing: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM capture_allocations WHERE payment_intent_id = $1)",
            )
            .bind(&intent_id)
            .fetch_one(&mut *tx)
            .await?;
            if existing {
                tx.rollback().await?;
                continue;
            }
            let captured: Option<(String, String, String, i64, String)> = sqlx::query_as(
                "SELECT pa.id, op.id, op.provider_id, op.routing_version, op.routing_reason
                 FROM payment_attempts pa
                 JOIN LATERAL (
                    SELECT * FROM provider_operations op
                    WHERE op.attempt_id = pa.id AND op.status = 'SUCCEEDED'
                      AND op.request->>'type' IN ('CHARGE', 'CAPTURE')
                    ORDER BY CASE WHEN op.request->>'type' = 'CAPTURE' THEN 0 ELSE 1 END, op.id DESC
                    LIMIT 1
                 ) op ON true
                 WHERE pa.payment_intent_id = $1 AND pa.status = 'CAPTURED'
                 ORDER BY pa.created_at DESC, pa.id DESC
                 LIMIT 1",
            )
            .bind(&intent_id)
            .fetch_optional(&mut *tx)
            .await?;
            let Some((attempt_id, _operation_id, provider_id, _routing_version, _reason)) =
                captured
            else {
                tx.rollback().await?;
                continue;
            };
            sqlx::query(
                "INSERT INTO capture_allocations
                 (id, payment_intent_id, merchant_id, provider_id, attempt_id, gross_amount)
                 VALUES ($1, $2, $3, $4, $5, $6)
                 ON CONFLICT (payment_intent_id) DO NOTHING",
            )
            .bind(Ulid::generate().to_string())
            .bind(&intent_id)
            .bind(&merchant_id)
            .bind(&provider_id)
            .bind(&attempt_id)
            .bind(amount)
            .execute(&mut *tx)
            .await?;
            let accounts = ensure_merchant_accounts(&mut tx, &merchant_id).await?;
            let clearing = clearing_account(&mut tx, &provider_id).await?;
            post_journal(
                &mut tx,
                "PAYMENT_ATTEMPT",
                &attempt_id,
                "CAPTURE",
                &currency,
                &[
                    PostingLine {
                        account_id: clearing,
                        direction: Direction::Debit,
                        amount,
                    },
                    PostingLine {
                        account_id: accounts.pending,
                        direction: Direction::Credit,
                        amount,
                    },
                ],
            )
            .await?;
            append_outbox(
                &mut tx,
                &merchant_id,
                "payment_intent",
                &intent_id,
                version,
                "payment.succeeded",
                json!({"payment_id": intent_id, "amount": amount, "currency": currency, "status": "SUCCEEDED", "backfilled": true}),
            )
            .await?;
            tx.commit().await?;
            backfilled += 1;
        }
        Ok(backfilled)
    }

    /// Refresh queue/reconciliation gauges from the authoritative database.
    pub async fn refresh_metrics(&self) -> anyhow::Result<()> {
        for state in ["READY", "LEASED", "DONE", "DEAD"] {
            metrics()
                .queue_depth
                .with_label_values(&["provider", state])
                .set(0);
        }
        for state in ["READY", "LEASED", "RETRY_WAIT", "DONE", "DEAD"] {
            metrics()
                .queue_depth
                .with_label_values(&["durable", state])
                .set(0);
        }
        for status in ["PENDING", "UNKNOWN"] {
            metrics()
                .reconciliation_unresolved
                .with_label_values(&[status])
                .set(0);
            metrics()
                .reconciliation_oldest_age
                .with_label_values(&[status])
                .set(0.0);
        }

        let provider_states: Vec<(String, i64)> =
            sqlx::query_as("SELECT state, count(*)::bigint FROM provider_jobs GROUP BY state")
                .fetch_all(&self.pool)
                .await?;
        for (state, count) in provider_states {
            metrics()
                .queue_depth
                .with_label_values(&["provider", &state])
                .set(count);
        }
        let durable_states: Vec<(String, i64)> =
            sqlx::query_as("SELECT state, count(*)::bigint FROM jobs GROUP BY state")
                .fetch_all(&self.pool)
                .await?;
        for (state, count) in durable_states {
            metrics()
                .queue_depth
                .with_label_values(&["durable", &state])
                .set(count);
        }
        let provider_age: (f64,) = sqlx::query_as(
            "SELECT COALESCE(EXTRACT(EPOCH FROM (now() - min(available_at))), 0)::float8
             FROM provider_jobs WHERE state IN ('READY', 'DEAD') AND available_at <= now()",
        )
        .fetch_one(&self.pool)
        .await?;
        metrics()
            .queue_oldest_age
            .with_label_values(&["provider"])
            .set(provider_age.0.max(0.0));
        let durable_age: (f64,) = sqlx::query_as(
            "SELECT COALESCE(EXTRACT(EPOCH FROM (now() - min(available_at))), 0)::float8
             FROM jobs WHERE state IN ('READY', 'RETRY_WAIT') AND available_at <= now()",
        )
        .fetch_one(&self.pool)
        .await?;
        metrics()
            .queue_oldest_age
            .with_label_values(&["durable"])
            .set(durable_age.0.max(0.0));
        let unresolved: Vec<(String, i64, f64)> = sqlx::query_as(
            "SELECT status, count(*)::bigint,
                    COALESCE(EXTRACT(EPOCH FROM (now() - min(created_at))), 0)::float8
             FROM provider_operations WHERE status IN ('PENDING', 'UNKNOWN') GROUP BY status",
        )
        .fetch_all(&self.pool)
        .await?;
        for (status, count, age) in unresolved {
            metrics()
                .reconciliation_unresolved
                .with_label_values(&[&status])
                .set(count);
            metrics()
                .reconciliation_oldest_age
                .with_label_values(&[&status])
                .set(age.max(0.0));
        }
        let outbox: (i64, f64) = sqlx::query_as(
            "SELECT count(*)::bigint,
                    COALESCE(EXTRACT(EPOCH FROM (now() - min(created_at))), 0)::float8
             FROM outbox_events WHERE published_at IS NULL",
        )
        .fetch_one(&self.pool)
        .await?;
        metrics().outbox_unpublished.set(outbox.0);
        metrics().outbox_oldest_age.set(outbox.1.max(0.0));
        Ok(())
    }

    pub async fn reconcile_provider_operation(&self, operation_id: &str) -> anyhow::Result<()> {
        let row: Option<(String, String, Value)> = sqlx::query_as(
            "SELECT provider_id, status, request FROM provider_operations WHERE id = $1",
        )
        .bind(operation_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some((provider_id, status, request)) = row else {
            return Ok(());
        };
        if !matches!(status.as_str(), "PENDING" | "UNKNOWN") {
            return Ok(());
        }
        let Some(provider) = self.routing.find_provider(&provider_id) else {
            return Ok(());
        };
        let response = self
            .client
            .get(format!("{}/operations/{}", provider.base_url, operation_id))
            .bearer_auth(provider.service_token())
            .send()
            .await?;
        if !response.status().is_success() {
            return Ok(());
        }
        let text = response.text().await?;
        let Ok(receipt) = serde_json::from_str::<OperationReceipt>(&text) else {
            return Ok(());
        };
        let verified = receipt.into_verified(&provider_id);
        if let Ok(request) = serde_json::from_value::<OperationRequest>(request)
            && verified.matches_request(&request)
            && verified.valid_shape(&request)
        {
            let mut tx = self.pool.begin().await?;
            apply_verified_result(&mut tx, &verified).await?;
            tx.commit().await?;
        }
        Ok(())
    }
}

pub async fn retry_or_dead_from_tx(
    tx: &mut Transaction<'_, Postgres>,
    kind: &str,
    logical_id: &str,
    error: &str,
) {
    let _ = sqlx::query(
        "INSERT INTO jobs (id, kind, logical_id, state, available_at, last_error)
         VALUES ($1, $2, $3, 'RETRY_WAIT', now() + interval '2 seconds', $4)
         ON CONFLICT (kind, logical_id) DO UPDATE
         SET state = 'RETRY_WAIT', available_at = now() + interval '2 seconds',
             last_error = EXCLUDED.last_error, updated_at = now()",
    )
    .bind(Ulid::generate().to_string())
    .bind(kind)
    .bind(logical_id)
    .bind(error)
    .execute(&mut **tx)
    .await;
}

pub fn provider_service_token<'a>(provider: &'a ProviderConfig) -> &'a str {
    provider.service_token()
}
