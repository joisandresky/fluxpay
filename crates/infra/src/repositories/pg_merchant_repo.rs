use fluxpay_core::{
    application::{errors::CoreRepositoryError, ports::merchant_repo::MerchantRepository},
    domain::merchant::MerchantInfo,
};
use sqlx::PgPool;

#[derive(Clone)]
pub struct PgMerchantRepository {
    pool: PgPool,
}

impl PgMerchantRepository {
    pub fn new(pool: &PgPool) -> Self {
        Self { pool: pool.clone() }
    }
}

#[async_trait::async_trait]
impl MerchantRepository for PgMerchantRepository {
    async fn list_memberships(
        &self,
        user_id: &str,
    ) -> Result<Vec<MerchantInfo>, CoreRepositoryError> {
        sqlx::query_as!(
            MerchantInfo,
            r#"
            SELECT m.id AS merchant_id, m.name AS merchant_name, mm.role
            FROM merchant_memberships AS mm
            JOIN merchants AS m ON m.id = mm.merchant_id
            WHERE mm.user_id = $1
              AND m.deleted_at IS NULL
            ORDER BY m.id
            "#,
            user_id
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| super::map_sqlx_error(e, None))
    }
}
