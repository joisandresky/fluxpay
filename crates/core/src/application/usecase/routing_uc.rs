use std::{collections::HashSet, sync::Arc};

use crate::{
    application::ports::routing_repo::{RoutingError, RoutingRepository},
    domain::routing::{RoutingView, UpdateRouting},
};

pub struct RoutingUsecase {
    repository: Arc<dyn RoutingRepository>,
}

impl RoutingUsecase {
    pub fn new(repository: Arc<dyn RoutingRepository>) -> Self {
        Self { repository }
    }

    pub async fn get(&self, merchant_id: &str) -> Result<RoutingView, RoutingError> {
        self.repository.get(merchant_id).await
    }

    pub async fn update(
        &self,
        merchant_id: &str,
        actor_id: Option<&str>,
        request: &UpdateRouting,
    ) -> Result<RoutingView, RoutingError> {
        if request.version == 0 {
            return Err(RoutingError::InvalidRules(
                "version must be a positive integer".into(),
            ));
        }
        if request.rules.is_empty() || request.rules.len() > 100 {
            return Err(RoutingError::InvalidRules(
                "rules must contain between 1 and 100 provider entries".into(),
            ));
        }
        let mut seen = HashSet::new();
        let mut any_enabled = false;
        for rule in &request.rules {
            let provider_id = rule.provider_id.trim();
            if provider_id.is_empty() || provider_id.len() > 64 {
                return Err(RoutingError::InvalidRules(
                    "provider_id must be 1 to 64 characters".into(),
                ));
            }
            if !seen.insert(provider_id.to_owned()) {
                return Err(RoutingError::InvalidRules(
                    "provider_id entries must be unique".into(),
                ));
            }
            if rule.priority > 1_000_000 {
                return Err(RoutingError::InvalidRules(
                    "priority must be between 0 and 1000000".into(),
                ));
            }
            any_enabled |= rule.enabled;
        }
        if !any_enabled {
            return Err(RoutingError::InvalidRules(
                "at least one provider must remain enabled".into(),
            ));
        }
        self.repository
            .update(merchant_id, actor_id, request.version, &request.rules)
            .await
    }
}
