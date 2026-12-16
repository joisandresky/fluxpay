use std::sync::Arc;
use std::time::Duration;

use fluxpay_core::{
    application::{errors::CoreRepositoryError, ports::ops_repo::OpsRepository},
    domain::ops::{
        AuditEventView, DurableJobView, ProviderFaultRequest, ProviderJobView, ReconciliationCase,
    },
};
use reqwest::Client;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::{events::record_audit, ledger::db_error, provider_routing::ProviderRouting};

pub struct PgOpsRepository {
    pool: PgPool,
    routing: Arc<ProviderRouting>,
    client: Client,
}

impl PgOpsRepository {
    pub fn new(pool: PgPool, routing: Arc<ProviderRouting>) -> Self {
        Self {
            pool,
            routing,
            client: Client::builder()
                .timeout(Duration::from_secs(5))
                .redirect(reqwest::redirect::Policy::none())
                .no_proxy()
                .build()
                .expect("ops HTTP client config is valid"),
        }
    }
}

#[derive(sqlx::FromRow)]
struct CaseRow {
    id: String,
    case_key: String,
    case_type: String,
    severity: String,
    provider_id: Option<String>,
    merchant_id: Option<String>,
    entity_type: Option<String>,
    entity_id: Option<String>,
    status: String,
    evidence: Value,
    resolution_reason: Option<String>,
    resolved_by: Option<String>,
    created_at: chrono::DateTime<chrono::Utc>,
    updated_at: chrono::DateTime<chrono::Utc>,
    last_checked_at: Option<chrono::DateTime<chrono::Utc>>,
    resolved_at: Option<chrono::DateTime<chrono::Utc>>,
}

impl From<CaseRow> for ReconciliationCase {
    fn from(row: CaseRow) -> Self {
        Self {
            id: row.id,
            case_key: row.case_key,
            case_type: row.case_type,
            severity: row.severity,
            provider_id: row.provider_id,
            merchant_id: row.merchant_id,
            entity_type: row.entity_type,
            entity_id: row.entity_id,
            status: row.status,
            evidence: row.evidence,
            resolution_reason: row.resolution_reason,
            resolved_by: row.resolved_by,
            created_at: row.created_at,
            updated_at: row.updated_at,
            last_checked_at: row.last_checked_at,
            resolved_at: row.resolved_at,
        }
    }
}

#[async_trait::async_trait]
impl OpsRepository for PgOpsRepository {
    async fn list_cases(&self) -> Result<Vec<ReconciliationCase>, CoreRepositoryError> {
        sqlx::query_as::<_, CaseRow>(
            "SELECT id, case_key, case_type, severity, provider_id, merchant_id, entity_type,
                    entity_id, status, evidence, resolution_reason, resolved_by, created_at,
                    updated_at, last_checked_at, resolved_at
             FROM reconciliation_cases
             ORDER BY created_at DESC, id DESC
             LIMIT 500",
        )
        .fetch_all(&self.pool)
        .await
        .map(|rows| rows.into_iter().map(ReconciliationCase::from).collect())
        .map_err(db_error)
    }

    async fn find_case(&self, id: &str) -> Result<Option<ReconciliationCase>, CoreRepositoryError> {
        sqlx::query_as::<_, CaseRow>(
            "SELECT id, case_key, case_type, severity, provider_id, merchant_id, entity_type,
                    entity_id, status, evidence, resolution_reason, resolved_by, created_at,
                    updated_at, last_checked_at, resolved_at
             FROM reconciliation_cases WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map(|row| row.map(ReconciliationCase::from))
        .map_err(db_error)
    }

    async fn recheck_case(
        &self,
        id: &str,
        evidence: Value,
    ) -> Result<Option<ReconciliationCase>, CoreRepositoryError> {
        let Some(case) = self.find_case(id).await? else {
            return Ok(None);
        };
        let mut refreshed = evidence;
        if let (Some(provider_id), Some(entity_type), Some(entity_id)) = (
            case.provider_id.as_deref(),
            case.entity_type.as_deref(),
            case.entity_id.as_deref(),
        ) && entity_type == "provider_operation"
            && let Some(provider) = self.routing.find_provider(provider_id)
            && provider.service_token() != ""
        {
            let url = format!("{}/operations/{}", provider.base_url, entity_id);
            match self
                .client
                .get(url)
                .bearer_auth(provider.service_token())
                .send()
                .await
            {
                Ok(response) => {
                    let status = response.status().as_u16();
                    let body: Value = response.json().await.unwrap_or(Value::Null);
                    if let Value::Object(map) = &mut refreshed {
                        map.insert(
                            "provider_check".into(),
                            json!({"status": status, "body": body}),
                        );
                        map.insert("checked_at".into(), json!(chrono::Utc::now().to_rfc3339()));
                    }
                }
                Err(error) => {
                    if let Value::Object(map) = &mut refreshed {
                        map.insert("provider_check".into(), json!({"error": error.to_string()}));
                    }
                }
            }
        }

        let row: Option<CaseRow> = sqlx::query_as(
            "UPDATE reconciliation_cases
             SET evidence = $2, last_checked_at = now(), updated_at = now(),
                 status = CASE WHEN status = 'OPEN' THEN 'INVESTIGATING' ELSE status END
             WHERE id = $1
             RETURNING id, case_key, case_type, severity, provider_id, merchant_id, entity_type,
                       entity_id, status, evidence, resolution_reason, resolved_by, created_at,
                       updated_at, last_checked_at, resolved_at",
        )
        .bind(id)
        .bind(refreshed)
        .fetch_optional(&self.pool)
        .await
        .map_err(db_error)?;
        Ok(row.map(ReconciliationCase::from))
    }

    async fn resolve_case(
        &self,
        id: &str,
        reason: &str,
        operator: &str,
    ) -> Result<Option<ReconciliationCase>, CoreRepositoryError> {
        let mut tx = self.pool.begin().await.map_err(db_error)?;
        let row: Option<CaseRow> = sqlx::query_as(
            "UPDATE reconciliation_cases
             SET status = 'RESOLVED', resolution_reason = $2, resolved_by = $3,
                 resolved_at = now(), updated_at = now()
             WHERE id = $1
             RETURNING id, case_key, case_type, severity, provider_id, merchant_id, entity_type,
                       entity_id, status, evidence, resolution_reason, resolved_by, created_at,
                       updated_at, last_checked_at, resolved_at",
        )
        .bind(id)
        .bind(reason)
        .bind(operator)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_error)?;
        let Some(row) = row else {
            return Ok(None);
        };
        record_audit(
            &mut tx,
            "OPERATOR",
            Some(operator),
            "reconciliation.resolved",
            Some("reconciliation_case"),
            Some(id),
            Some(reason),
            json!({"case_type": row.case_type, "case_key": row.case_key}),
        )
        .await?;
        tx.commit().await.map_err(db_error)?;
        Ok(Some(row.into()))
    }

    async fn list_audit(&self) -> Result<Vec<AuditEventView>, CoreRepositoryError> {
        sqlx::query_as::<_, (String, String, Option<String>, String, Option<String>, Option<String>, Option<String>, Value, chrono::DateTime<chrono::Utc>)>(
            "SELECT id, actor_type, actor_id, action, resource_type, resource_id, reason, metadata, created_at
             FROM audit_events ORDER BY created_at DESC, id DESC LIMIT 500",
        )
        .fetch_all(&self.pool)
        .await
        .map(|rows| {
            rows.into_iter()
                .map(
                    |(
                        id,
                        actor_type,
                        actor_id,
                        action,
                        resource_type,
                        resource_id,
                        reason,
                        metadata,
                        created_at,
                    )| AuditEventView {
                        id,
                        actor_type,
                        actor_id,
                        action,
                        resource_type,
                        resource_id,
                        reason,
                        metadata,
                        created_at,
                    },
                )
                .collect()
        })
        .map_err(db_error)
    }

    async fn record_audit(
        &self,
        actor_type: &str,
        actor_id: Option<&str>,
        action: &str,
        resource_type: Option<&str>,
        resource_id: Option<&str>,
        reason: Option<&str>,
        metadata: Value,
    ) -> Result<(), CoreRepositoryError> {
        let mut tx = self.pool.begin().await.map_err(db_error)?;
        record_audit(
            &mut tx,
            actor_type,
            actor_id,
            action,
            resource_type,
            resource_id,
            reason,
            metadata,
        )
        .await?;
        tx.commit().await.map_err(db_error)?;
        Ok(())
    }

    async fn list_provider_jobs(&self) -> Result<Vec<ProviderJobView>, CoreRepositoryError> {
        sqlx::query_as::<
            _,
            (
                String,
                String,
                Option<String>,
                String,
                String,
                i32,
                chrono::DateTime<chrono::Utc>,
                Option<chrono::DateTime<chrono::Utc>>,
            ),
        >(
            "SELECT job.operation_id, op.provider_id, op.request->>'type', op.status,
                    job.state, job.attempts, job.available_at, job.lease_until
             FROM provider_jobs job
             JOIN provider_operations op ON op.id = job.operation_id
             ORDER BY job.available_at, job.operation_id
             LIMIT 500",
        )
        .fetch_all(&self.pool)
        .await
        .map(|rows| {
            rows.into_iter()
                .map(
                    |(
                        operation_id,
                        provider_id,
                        operation_type,
                        operation_status,
                        state,
                        attempts,
                        available_at,
                        lease_until,
                    )| ProviderJobView {
                        operation_id,
                        provider_id,
                        operation_type,
                        operation_status,
                        state,
                        attempts,
                        available_at,
                        lease_until,
                    },
                )
                .collect()
        })
        .map_err(db_error)
    }

    async fn list_durable_jobs(&self) -> Result<Vec<DurableJobView>, CoreRepositoryError> {
        sqlx::query_as::<
            _,
            (
                String,
                String,
                String,
                String,
                i32,
                chrono::DateTime<chrono::Utc>,
                Option<chrono::DateTime<chrono::Utc>>,
                Option<String>,
            ),
        >(
            "SELECT id, kind, logical_id, state, attempts, available_at, lease_until, last_error
             FROM jobs ORDER BY available_at, id LIMIT 500",
        )
        .fetch_all(&self.pool)
        .await
        .map(|rows| {
            rows.into_iter()
                .map(
                    |(
                        id,
                        kind,
                        logical_id,
                        state,
                        attempts,
                        available_at,
                        lease_until,
                        last_error,
                    )| DurableJobView {
                        id,
                        kind,
                        logical_id,
                        state,
                        attempts,
                        available_at,
                        lease_until,
                        last_error,
                    },
                )
                .collect()
        })
        .map_err(db_error)
    }

    async fn replay_provider_job(&self, operation_id: &str) -> Result<bool, CoreRepositoryError> {
        let updated = sqlx::query(
            "UPDATE provider_jobs
             SET state = 'READY', available_at = now(), lease_token = NULL,
                 lease_until = NULL, attempts = 0
             WHERE operation_id = $1",
        )
        .bind(operation_id)
        .execute(&self.pool)
        .await
        .map_err(db_error)?
        .rows_affected()
            > 0;
        Ok(updated)
    }

    async fn replay_durable_job(&self, id: &str) -> Result<bool, CoreRepositoryError> {
        let updated = sqlx::query(
            "UPDATE jobs
             SET state = 'READY', available_at = now(), lease_token = NULL,
                 lease_until = NULL, attempts = 0, last_error = NULL, updated_at = now()
             WHERE id = $1",
        )
        .bind(id)
        .execute(&self.pool)
        .await
        .map_err(db_error)?
        .rows_affected()
            > 0;
        Ok(updated)
    }

    async fn list_providers(&self) -> Result<Value, CoreRepositoryError> {
        let providers: Vec<Value> = self
            .routing
            .provider_descriptors()
            .into_iter()
            .map(|provider| {
                json!({
                    "id": provider.id,
                    "base_url": provider.base_url,
                    "enabled": provider.enabled,
                    "priority": provider.priority,
                    "capabilities": provider.capabilities,
                })
            })
            .collect();
        Ok(json!({
            "version": self.routing.config_version(),
            "providers": providers,
        }))
    }

    async fn provider_fault(
        &self,
        provider_id: &str,
        request: &ProviderFaultRequest,
    ) -> Result<Value, CoreRepositoryError> {
        let provider = self
            .routing
            .find_provider(provider_id)
            .ok_or(CoreRepositoryError::NotFound)?;
        let operator_token = provider
            .operator_token()
            .ok_or(CoreRepositoryError::Unavailable)?;
        let response = self
            .client
            .post(format!("{}/admin/faults", provider.base_url))
            .bearer_auth(operator_token)
            .json(&json!({
                "scenario": request.scenario,
                "operation_id": request.operation_id,
                "count": request.count.unwrap_or(1),
                "delay_ms": request.delay_ms,
            }))
            .send()
            .await
            .map_err(|_| CoreRepositoryError::Unavailable)?;
        if !response.status().is_success() {
            return Err(CoreRepositoryError::Unavailable);
        }
        response
            .json()
            .await
            .map_err(|_| CoreRepositoryError::Unavailable)
    }
}
