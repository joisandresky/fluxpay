use crate::{
    application::errors::CoreRepositoryError,
    domain::ops::{
        AuditEventView, DurableJobView, ProviderFaultRequest, ProviderJobView, ReconciliationCase,
    },
};

#[async_trait::async_trait]
pub trait OpsRepository: Send + Sync {
    async fn list_cases(&self) -> Result<Vec<ReconciliationCase>, CoreRepositoryError>;

    async fn find_case(&self, id: &str) -> Result<Option<ReconciliationCase>, CoreRepositoryError>;

    async fn recheck_case(
        &self,
        id: &str,
        evidence: serde_json::Value,
    ) -> Result<Option<ReconciliationCase>, CoreRepositoryError>;

    async fn resolve_case(
        &self,
        id: &str,
        reason: &str,
        operator: &str,
    ) -> Result<Option<ReconciliationCase>, CoreRepositoryError>;

    async fn list_audit(&self) -> Result<Vec<AuditEventView>, CoreRepositoryError>;

    async fn record_audit(
        &self,
        actor_type: &str,
        actor_id: Option<&str>,
        action: &str,
        resource_type: Option<&str>,
        resource_id: Option<&str>,
        reason: Option<&str>,
        metadata: serde_json::Value,
    ) -> Result<(), CoreRepositoryError>;

    async fn list_provider_jobs(&self) -> Result<Vec<ProviderJobView>, CoreRepositoryError>;

    async fn list_durable_jobs(&self) -> Result<Vec<DurableJobView>, CoreRepositoryError>;

    async fn replay_provider_job(&self, operation_id: &str) -> Result<bool, CoreRepositoryError>;

    async fn replay_durable_job(&self, id: &str) -> Result<bool, CoreRepositoryError>;

    async fn list_providers(&self) -> Result<serde_json::Value, CoreRepositoryError>;

    async fn provider_fault(
        &self,
        provider_id: &str,
        request: &ProviderFaultRequest,
    ) -> Result<serde_json::Value, CoreRepositoryError>;
}
