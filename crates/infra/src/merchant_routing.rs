use std::sync::Arc;

use fluxpay_core::{
    application::{errors::CoreRepositoryError, ports::checkout_repo::CheckoutRouting},
    domain::payment::{CaptureMode, PaymentMethod},
};
use sqlx::{PgConnection, PgPool};

use crate::{
    ledger::db_error,
    provider_routing::{ProviderRouting, RoutingOverride},
};

pub async fn load_overrides(
    conn: &mut PgConnection,
    merchant_id: &str,
) -> Result<(Option<u32>, Vec<RoutingOverride>), CoreRepositoryError> {
    let version: Option<i32> =
        sqlx::query_scalar("SELECT version FROM merchant_routing_configs WHERE merchant_id = $1")
            .bind(merchant_id)
            .fetch_optional(&mut *conn)
            .await
            .map_err(db_error)?;
    let rows: Vec<(String, bool, i32)> = sqlx::query_as(
        "SELECT provider_id, enabled, priority
         FROM merchant_routing_rules
         WHERE merchant_id = $1",
    )
    .bind(merchant_id)
    .fetch_all(&mut *conn)
    .await
    .map_err(db_error)?;
    Ok((
        version.map(|value| value.max(1) as u32),
        rows.into_iter()
            .map(|(provider_id, enabled, priority)| RoutingOverride {
                provider_id,
                enabled,
                priority: priority.max(0) as u32,
            })
            .collect(),
    ))
}

pub async fn supports_for_merchant(
    pool: &PgPool,
    routing: &ProviderRouting,
    merchant_id: &str,
    method: PaymentMethod,
    mode: CaptureMode,
) -> Result<bool, CoreRepositoryError> {
    let mut conn = pool.acquire().await.map_err(db_error)?;
    let (version, overrides) = load_overrides(&mut conn, merchant_id).await?;
    Ok(routing
        .select_with_overrides(method, mode, &overrides, version)
        .is_some())
}

pub struct MerchantRouting {
    pool: PgPool,
    base: Arc<ProviderRouting>,
}

impl MerchantRouting {
    pub fn new(pool: PgPool, base: Arc<ProviderRouting>) -> Self {
        Self { pool, base }
    }
}

#[async_trait::async_trait]
impl CheckoutRouting for MerchantRouting {
    async fn supports(
        &self,
        merchant_id: &str,
        method: PaymentMethod,
        mode: CaptureMode,
    ) -> Result<bool, CoreRepositoryError> {
        supports_for_merchant(&self.pool, &self.base, merchant_id, method, mode).await
    }
}
