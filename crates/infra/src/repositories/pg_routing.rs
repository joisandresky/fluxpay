use std::{collections::HashSet, sync::Arc};

use fluxpay_core::{
    application::ports::routing_repo::{RoutingError, RoutingRepository},
    domain::routing::{RoutingProvider, RoutingRuleInput, RoutingView},
};
use serde_json::json;
use sqlx::PgPool;

use crate::{
    events::record_audit, ledger::db_error, merchant_routing::load_overrides,
    provider_routing::ProviderRouting,
};

pub struct PgRoutingRepository {
    pool: PgPool,
    base: Arc<ProviderRouting>,
}

impl PgRoutingRepository {
    pub fn new(pool: PgPool, base: Arc<ProviderRouting>) -> Self {
        Self { pool, base }
    }
}

async fn build_view(
    pool: &PgPool,
    base: &ProviderRouting,
    merchant_id: &str,
) -> Result<RoutingView, RoutingError> {
    let mut conn = pool.acquire().await.map_err(db_error)?;
    let (custom_version, overrides) = load_overrides(&mut conn, merchant_id).await?;
    let mut providers: Vec<RoutingProvider> = base
        .provider_descriptors()
        .into_iter()
        .map(|provider| {
            let rule = overrides
                .iter()
                .find(|rule| rule.provider_id == provider.id);
            let enabled = match rule {
                Some(rule) => provider.enabled && rule.enabled,
                None => provider.enabled,
            };
            let priority = rule.map_or(provider.priority, |rule| rule.priority);
            RoutingProvider {
                id: provider.id,
                enabled,
                priority,
                capabilities: provider.capabilities,
                overridden: rule.is_some(),
            }
        })
        .collect();
    providers.sort_by(|a, b| (a.priority, a.id.as_str()).cmp(&(b.priority, b.id.as_str())));
    Ok(RoutingView {
        version: custom_version.unwrap_or_else(|| base.config_version()),
        source: if custom_version.is_some() {
            "merchant".into()
        } else {
            "environment".into()
        },
        selection: "lowest_priority_then_provider_id".into(),
        providers,
    })
}

#[async_trait::async_trait]
impl RoutingRepository for PgRoutingRepository {
    async fn get(&self, merchant_id: &str) -> Result<RoutingView, RoutingError> {
        build_view(&self.pool, &self.base, merchant_id).await
    }

    async fn update(
        &self,
        merchant_id: &str,
        actor_id: Option<&str>,
        expected_version: u32,
        rules: &[RoutingRuleInput],
    ) -> Result<RoutingView, RoutingError> {
        let known: HashSet<String> = self
            .base
            .provider_descriptors()
            .into_iter()
            .map(|provider| provider.id)
            .collect();
        for rule in rules {
            if !known.contains(&rule.provider_id) {
                return Err(RoutingError::UnknownProvider(rule.provider_id.clone()));
            }
        }
        if rules.len() != known.len() {
            return Err(RoutingError::InvalidRules(
                "rules must include every configured provider".into(),
            ));
        }
        let mut tx = self.pool.begin().await.map_err(db_error)?;
        let merchant_exists: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM merchants WHERE id = $1 AND deleted_at IS NULL)",
        )
        .bind(merchant_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_error)?;
        if !merchant_exists {
            return Err(RoutingError::UnknownProvider(merchant_id.to_owned()));
        }
        let existing_version: Option<i32> = sqlx::query_scalar(
            "SELECT version FROM merchant_routing_configs WHERE merchant_id = $1 FOR UPDATE",
        )
        .bind(merchant_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_error)?;
        let current_version = existing_version
            .map(|value| value.max(1) as u32)
            .unwrap_or_else(|| self.base.config_version());
        if current_version != expected_version {
            return Err(RoutingError::VersionConflict);
        }

        let mut enabled_count = 0;
        for rule in rules {
            let provider = self
                .base
                .find_provider(&rule.provider_id)
                .ok_or_else(|| RoutingError::UnknownProvider(rule.provider_id.clone()))?;
            if rule.enabled && !provider.is_enabled() {
                return Err(RoutingError::InvalidRules(format!(
                    "provider {} is disabled by server configuration",
                    rule.provider_id
                )));
            }
            if rule.enabled {
                enabled_count += 1;
            }
        }
        if enabled_count == 0 {
            return Err(RoutingError::InvalidRules(
                "at least one provider must remain enabled".into(),
            ));
        }

        let next_version = current_version
            .checked_add(1)
            .ok_or_else(|| RoutingError::InvalidRules("routing version overflow".into()))?;
        sqlx::query(
            "INSERT INTO merchant_routing_configs (merchant_id, version, updated_by, updated_at)
             VALUES ($1, $2, $3, now())
             ON CONFLICT (merchant_id) DO UPDATE
             SET version = EXCLUDED.version, updated_by = EXCLUDED.updated_by, updated_at = now()",
        )
        .bind(merchant_id)
        .bind(next_version as i32)
        .bind(actor_id)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
        sqlx::query("DELETE FROM merchant_routing_rules WHERE merchant_id = $1")
            .bind(merchant_id)
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
        for rule in rules {
            sqlx::query(
                "INSERT INTO merchant_routing_rules (merchant_id, provider_id, enabled, priority)
                 VALUES ($1, $2, $3, $4)",
            )
            .bind(merchant_id)
            .bind(rule.provider_id.trim())
            .bind(rule.enabled)
            .bind(rule.priority as i32)
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
        }
        record_audit(
            &mut tx,
            "MERCHANT",
            actor_id,
            "routing.updated",
            Some("merchant_routing_config"),
            Some(merchant_id),
            None,
            json!({
                "version": next_version,
                "previous_version": current_version,
                "rules": rules.iter().map(|rule| json!({
                    "provider_id": rule.provider_id,
                    "enabled": rule.enabled,
                    "priority": rule.priority,
                })).collect::<Vec<_>>(),
            }),
        )
        .await
        .map_err(RoutingError::Repository)?;
        tx.commit().await.map_err(db_error)?;
        build_view(&self.pool, &self.base, merchant_id).await
    }
}
