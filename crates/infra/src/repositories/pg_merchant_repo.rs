use fluxpay_core::{
    application::{errors::CoreRepositoryError, ports::merchant_repo::MerchantRepository}, domain::merchant::{Merchant, MerchantInfo, MerchantMember},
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

    async fn get_members_by_merchant_id(
        &self,
        merchant_id: &str,
    ) -> Result<Vec<MerchantMember>, CoreRepositoryError> {
        sqlx::query_as!(
            MerchantMember,
            r#"
            SELECT u.id AS user_id, u.email, mm.role
            FROM merchant_memberships AS mm
            JOIN merchants AS m ON m.id = mm.merchant_id
            JOIN users AS u ON u.id = mm.user_id
            WHERE mm.merchant_id = $1
              AND m.deleted_at IS NULL
              AND u.deleted_at IS NULL
            ORDER BY mm.created_at, u.id
            "#,
            merchant_id
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| super::map_sqlx_error(e, None))
    }

    async fn create_with_owner(
        &self,
        user_id: &str,
        merchant: Merchant,
    ) -> Result<Merchant, CoreRepositoryError> {
        let mut tx = self.pool.begin().await.map_err(|e| super::map_sqlx_error(e, None))?;

        let merchant = sqlx::query_as!(
            Merchant,
            r#"
            INSERT INTO merchants (id, name, email, address, phone_number, website)
            VALUES ($1, $2, $3, $4, $5, $6)
            RETURNING id, name, email, address, phone_number, website, created_at, updated_at, deleted_at
            "#,
            merchant.id,
            merchant.name,
            merchant.email,
            merchant.address,
            merchant.phone_number,
            merchant.website
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| super::map_sqlx_error(e, Some("merchants_email_key")))?;

        sqlx::query!(
            r#"
            INSERT INTO merchant_memberships (user_id, merchant_id, role)
            VALUES ($1, $2, 'owner')
            "#,
            user_id,
            merchant.id
        )
        .execute(&mut *tx)
        .await
        .map_err(|e| super::map_sqlx_error(e, None))?;

        tx.commit()
            .await
            .map_err(|e| super::map_sqlx_error(e, None))?;

        Ok(merchant)
    }
}
