use std::collections::HashSet;

use anyhow::{Context, ensure};
use fluxpay_core::domain::payment::{CaptureMode, PaymentMethod};
use serde::Deserialize;
use url::Url;

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderRouting {
    version: u32,
    providers: Vec<ProviderConfig>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderConfig {
    pub id: String,
    pub base_url: String,
    enabled: bool,
    priority: u32,
    capabilities: Vec<Capability>,
    token_env: String,
    #[serde(default)]
    webhook_secret_env: String,
    #[serde(default)]
    operator_token_env: String,
    #[serde(skip)]
    service_token: String,
    #[serde(skip)]
    webhook_secret: String,
    #[serde(skip)]
    operator_token: String,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Capability {
    method: PaymentMethod,
    capture_mode: CaptureMode,
}

pub struct ProviderDescriptor {
    pub id: String,
    pub base_url: String,
    pub enabled: bool,
    pub priority: u32,
    pub capabilities: Vec<serde_json::Value>,
}

pub struct ProviderSelection<'a> {
    pub provider: &'a ProviderConfig,
    pub config_version: u32,
    pub reason: &'static str,
}

#[derive(Clone, Debug)]
pub struct RoutingOverride {
    pub provider_id: String,
    pub enabled: bool,
    pub priority: u32,
}

impl Default for ProviderRouting {
    fn default() -> Self {
        Self {
            version: 1,
            providers: Vec::new(),
        }
    }
}

impl ProviderRouting {
    pub fn from_json(
        json: &str,
        resolve_token: impl Fn(&str) -> Option<String>,
    ) -> anyhow::Result<Self> {
        if json.trim().is_empty() {
            return Ok(Self::default());
        }

        let mut routing: Self =
            serde_json::from_str(json).context("invalid PSP_ROUTING_JSON format")?;
        ensure!(routing.version > 0, "routing version must be positive");

        let mut ids = HashSet::new();
        let mut origins = HashSet::new();

        for provider in &mut routing.providers {
            let id = provider.id.as_str();
            ensure!(
                !id.is_empty()
                    && id.len() <= 64
                    && id
                        .bytes()
                        .all(|ch| ch.is_ascii_alphanumeric() || ch == b'-'),
                "invalid provider id"
            );
            ensure!(ids.insert(id), "duplicate provider id {id}");

            let url = Url::parse(&provider.base_url)
                .map_err(|_| anyhow::anyhow!("invalid base URL for provider {id}"))?;
            ensure!(
                matches!(url.scheme(), "http" | "https")
                    && url.host().is_some()
                    && url.username().is_empty()
                    && url.password().is_none()
                    && url.path() == "/"
                    && url.query().is_none()
                    && url.fragment().is_none(),
                "base URL for provider {id} must be an HTTP(S) origin"
            );
            let origin = url.origin().ascii_serialization();
            ensure!(
                origins.insert(origin.clone()),
                "duplicate origin for provider {id}"
            );
            provider.base_url = origin;

            let token = resolve_token(&provider.token_env).filter(|token| {
                token.len() >= 32 && token.bytes().all(|byte| byte.is_ascii_graphic())
            });
            if provider.enabled {
                ensure!(
                    !provider.capabilities.is_empty(),
                    "no capabilities configured for provider {id}"
                );
                ensure!(
                    token.is_some(),
                    "missing or invalid service token for provider {id}"
                );
            }

            provider.service_token = token.unwrap_or_default();
            provider.webhook_secret = if provider.webhook_secret_env.is_empty() {
                String::new()
            } else {
                resolve_token(&provider.webhook_secret_env).unwrap_or_default()
            };
            provider.operator_token = if provider.operator_token_env.is_empty() {
                String::new()
            } else {
                resolve_token(&provider.operator_token_env).unwrap_or_default()
            };
        }

        routing
            .providers
            .sort_by(|a, b| (a.priority, a.id.as_str()).cmp(&(b.priority, b.id.as_str())));

        Ok(routing)
    }

    pub fn resolve_operation(&self, id: &str, origin: &str) -> Option<&ProviderConfig> {
        self.providers.iter().find(|provider| {
            provider.id == id && provider.base_url == origin && !provider.service_token.is_empty()
        })
    }

    pub fn config_version(&self) -> u32 {
        self.version
    }

    pub fn provider_descriptors(&self) -> Vec<ProviderDescriptor> {
        self.providers
            .iter()
            .map(|provider| ProviderDescriptor {
                id: provider.id.clone(),
                base_url: provider.base_url.clone(),
                enabled: provider.enabled,
                priority: provider.priority,
                capabilities: provider
                    .capabilities
                    .iter()
                    .map(|capability| {
                        serde_json::json!({
                            "method": capability.method.as_str(),
                            "capture_mode": capability.capture_mode.as_str(),
                        })
                    })
                    .collect(),
            })
            .collect()
    }

    pub fn find_provider(&self, id: &str) -> Option<&ProviderConfig> {
        self.providers.iter().find(|provider| provider.id == id)
    }

    pub fn default_provider(&self) -> Option<&ProviderConfig> {
        self.providers
            .iter()
            .find(|provider| provider.enabled && !provider.service_token.is_empty())
    }

    pub fn select(
        &self,
        method: PaymentMethod,
        capture_mode: CaptureMode,
    ) -> Option<ProviderSelection<'_>> {
        self.select_with_overrides(method, capture_mode, &[], None)
    }

    pub fn select_with_overrides(
        &self,
        method: PaymentMethod,
        capture_mode: CaptureMode,
        overrides: &[RoutingOverride],
        custom_version: Option<u32>,
    ) -> Option<ProviderSelection<'_>> {
        let mut eligible: Vec<(u32, &str, &ProviderConfig)> = self
            .providers
            .iter()
            .filter_map(|provider| {
                let (enabled, priority) = match overrides
                    .iter()
                    .find(|rule| rule.provider_id == provider.id)
                {
                    Some(rule) => (provider.enabled && rule.enabled, rule.priority),
                    None => (provider.enabled, provider.priority),
                };
                (enabled
                    && provider.capabilities.iter().any(|capability| {
                        capability.method == method && capability.capture_mode == capture_mode
                    }))
                .then_some((priority, provider.id.as_str(), provider))
            })
            .collect();
        eligible.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
        let (_, _, provider) = eligible.into_iter().next()?;

        Some(ProviderSelection {
            provider,
            config_version: custom_version.unwrap_or(self.version),
            reason: if custom_version.is_some() {
                "merchant_routing_override"
            } else {
                "matching_capability_then_priority_and_id"
            },
        })
    }

    pub fn default_provider_with_overrides(
        &self,
        overrides: &[RoutingOverride],
        custom_version: Option<u32>,
    ) -> Option<ProviderSelection<'_>> {
        let mut eligible: Vec<(u32, &str, &ProviderConfig)> = self
            .providers
            .iter()
            .filter_map(|provider| {
                let (enabled, priority) = match overrides
                    .iter()
                    .find(|rule| rule.provider_id == provider.id)
                {
                    Some(rule) => (provider.enabled && rule.enabled, rule.priority),
                    None => (provider.enabled, provider.priority),
                };
                (enabled && !provider.service_token.is_empty()).then_some((
                    priority,
                    provider.id.as_str(),
                    provider,
                ))
            })
            .collect();
        eligible.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
        let (_, _, provider) = eligible.into_iter().next()?;
        Some(ProviderSelection {
            provider,
            config_version: custom_version.unwrap_or(self.version),
            reason: if custom_version.is_some() {
                "merchant_routing_override"
            } else {
                "default_provider_for_payout"
            },
        })
    }
}

impl ProviderConfig {
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn service_token(&self) -> &str {
        &self.service_token
    }

    pub fn webhook_secret(&self) -> Option<&str> {
        (!self.webhook_secret.is_empty()).then_some(self.webhook_secret.as_str())
    }

    pub fn operator_token(&self) -> Option<&str> {
        (!self.operator_token.is_empty()).then_some(self.operator_token.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn provider(id: &str, port: u16, priority: u32, enabled: bool, mode: &str) -> Value {
        json!({
            "id": id,
            "base_url": format!("http://127.0.0.1:{port}"),
            "enabled": enabled,
            "priority": priority,
            "capabilities": [{"method": "CARD_TEST", "capture_mode": mode}],
            "token_env": "PSP_TOKEN",
        })
    }

    fn routing(providers: Vec<Value>) -> anyhow::Result<ProviderRouting> {
        ProviderRouting::from_json(
            &json!({"version": 3, "providers": providers}).to_string(),
            |name| (name == "PSP_TOKEN").then(|| "test-service-token".repeat(2)),
        )
    }

    #[test]
    fn routes_by_enablement_capability_priority_and_stable_id() {
        let mut providers = vec![
            provider("provider-disabled", 8083, 1, false, "AUTOMATIC"),
            provider("provider-manual", 8084, 2, true, "MANUAL"),
            provider("provider-b", 8082, 10, true, "AUTOMATIC"),
            provider("provider-a", 8081, 10, true, "AUTOMATIC"),
        ];

        let config = routing(providers.clone()).unwrap();
        let selected = config
            .select(PaymentMethod::CardTest, CaptureMode::Automatic)
            .unwrap();
        assert_eq!(selected.provider.id, "provider-a");
        assert_eq!(selected.provider.base_url, "http://127.0.0.1:8081");
        assert_eq!(selected.config_version, 3);
        assert_eq!(selected.reason, "matching_capability_then_priority_and_id");
        assert_eq!(
            config
                .select(PaymentMethod::CardTest, CaptureMode::Manual)
                .unwrap()
                .provider
                .id,
            "provider-manual",
        );
        assert!(
            config
                .select(PaymentMethod::QrTest, CaptureMode::Automatic)
                .is_none()
        );

        providers[2]["priority"] = json!(5);
        let config = routing(providers).unwrap();
        assert_eq!(
            config
                .select(PaymentMethod::CardTest, CaptureMode::Automatic)
                .unwrap()
                .provider
                .id,
            "provider-b",
        );
    }

    #[test]
    fn rejects_invalid_provider_config() {
        let a = provider("provider-a", 8081, 1, true, "AUTOMATIC");
        assert!(routing(vec![a.clone(), a.clone()]).is_err());
        assert!(
            routing(vec![
                a.clone(),
                provider("provider-b", 8081, 2, true, "AUTOMATIC")
            ])
            .is_err()
        );

        let mut missing_token = a.clone();
        missing_token["token_env"] = json!("MISSING");
        assert!(routing(vec![missing_token]).is_err());

        let mut invalid_origin = a;
        invalid_origin["base_url"] = json!("http://127.0.0.1:8081/operations");
        assert!(routing(vec![invalid_origin]).is_err());
    }
}
