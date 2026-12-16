use std::sync::Arc;

use crate::{
    application::{errors::CoreUsecaseError, ports::ops_repo::OpsRepository},
    domain::ops::{
        AuditEventView, DurableJobView, ProviderFaultRequest, ProviderJobView, ReconciliationCase,
    },
};

pub struct OpsUsecase {
    repository: Arc<dyn OpsRepository>,
}

impl OpsUsecase {
    pub fn new(repository: Arc<dyn OpsRepository>) -> Self {
        Self { repository }
    }

    pub async fn list_cases(&self) -> Result<Vec<ReconciliationCase>, CoreUsecaseError> {
        Ok(self.repository.list_cases().await?)
    }

    pub async fn recheck_case(
        &self,
        id: &str,
        operator: &str,
    ) -> Result<ReconciliationCase, CoreUsecaseError> {
        let case = self
            .repository
            .find_case(id)
            .await?
            .ok_or(CoreUsecaseError::NotFound)?;
        let evidence = self.repository.recheck_case(id, case.evidence).await?;
        self.repository
            .record_audit(
                "OPERATOR",
                Some(operator),
                "reconciliation.rechecked",
                Some("reconciliation_case"),
                Some(id),
                None,
                serde_json::json!({"case_type": case.case_type}),
            )
            .await?;
        evidence.ok_or(CoreUsecaseError::NotFound)
    }

    pub async fn resolve_case(
        &self,
        id: &str,
        reason: &str,
        operator: &str,
    ) -> Result<ReconciliationCase, CoreUsecaseError> {
        let reason = reason.trim();
        if reason.is_empty() || reason.len() > 1000 {
            return Err(CoreUsecaseError::InvalidWebhookEndpoint);
        }
        self.repository
            .resolve_case(id, reason, operator)
            .await?
            .ok_or(CoreUsecaseError::NotFound)
    }

    pub async fn list_audit(&self) -> Result<Vec<AuditEventView>, CoreUsecaseError> {
        Ok(self.repository.list_audit().await?)
    }

    pub async fn list_provider_jobs(&self) -> Result<Vec<ProviderJobView>, CoreUsecaseError> {
        Ok(self.repository.list_provider_jobs().await?)
    }

    pub async fn list_durable_jobs(&self) -> Result<Vec<DurableJobView>, CoreUsecaseError> {
        Ok(self.repository.list_durable_jobs().await?)
    }

    pub async fn replay_provider_job(
        &self,
        operation_id: &str,
        operator: &str,
    ) -> Result<(), CoreUsecaseError> {
        if !self.repository.replay_provider_job(operation_id).await? {
            return Err(CoreUsecaseError::NotFound);
        }
        self.repository
            .record_audit(
                "OPERATOR",
                Some(operator),
                "provider_job.replayed",
                Some("provider_operation"),
                Some(operation_id),
                None,
                serde_json::json!({}),
            )
            .await?;
        Ok(())
    }

    pub async fn replay_durable_job(
        &self,
        id: &str,
        operator: &str,
    ) -> Result<(), CoreUsecaseError> {
        if !self.repository.replay_durable_job(id).await? {
            return Err(CoreUsecaseError::NotFound);
        }
        self.repository
            .record_audit(
                "OPERATOR",
                Some(operator),
                "job.replayed",
                Some("job"),
                Some(id),
                None,
                serde_json::json!({}),
            )
            .await?;
        Ok(())
    }

    pub async fn list_providers(&self) -> Result<serde_json::Value, CoreUsecaseError> {
        Ok(self.repository.list_providers().await?)
    }

    pub async fn set_provider_fault(
        &self,
        provider_id: &str,
        request: &ProviderFaultRequest,
        operator: &str,
    ) -> Result<serde_json::Value, CoreUsecaseError> {
        let result = self.repository.provider_fault(provider_id, request).await?;
        self.repository
            .record_audit(
                "OPERATOR",
                Some(operator),
                "provider.fault_configured",
                Some("provider"),
                Some(provider_id),
                None,
                serde_json::json!({"scenario": request.scenario}),
            )
            .await?;
        Ok(result)
    }
}
