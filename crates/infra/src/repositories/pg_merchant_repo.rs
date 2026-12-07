use fluxpay_core::{
    application::{errors::CoreRepositoryError, ports::merchant_repo::MerchantRepository},
    domain::merchant::{Merchant, MerchantInfo, MerchantMember, MerchantRole},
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
    async fn get_member_role(
        &self,
        merchant_id: &str,
        user_id: &str,
    ) -> Result<Option<MerchantRole>, CoreRepositoryError> {
        let role = sqlx::query_scalar!(
            r#"
            SELECT mm.role
            FROM merchant_memberships AS mm
            JOIN merchants AS m ON m.id = mm.merchant_id
            JOIN users AS u ON u.id = mm.user_id
            WHERE mm.merchant_id = $1
              AND mm.user_id = $2
              AND m.deleted_at IS NULL
              AND u.deleted_at IS NULL
            "#,
            merchant_id,
            user_id
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(|error| super::map_sqlx_error(error, None))?;

        match role.as_deref() {
            Some("owner") => Ok(Some(MerchantRole::Owner)),
            Some("viewer") => Ok(Some(MerchantRole::Viewer)),
            None => Ok(None),
            Some(_) => Err(CoreRepositoryError::Unexpected),
        }
    }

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
        user_id: &str,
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
              AND EXISTS (
                  SELECT 1
                  FROM merchant_memberships AS actor
                  WHERE actor.merchant_id = mm.merchant_id
                    AND actor.user_id = $2
                    AND actor.role = 'owner'
              )
            ORDER BY mm.created_at, u.id
            "#,
            merchant_id,
            user_id
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| super::map_sqlx_error(e, None))
    }

    async fn get_merchant_by_id(
        &self,
        merchant_id: &str,
        user_id: &str,
    ) -> Result<Option<Merchant>, CoreRepositoryError> {
        sqlx::query_as!(
            Merchant,
            r#"
            SELECT m.id, m.name, m.email, m.address, m.phone_number, m.website, m.created_at, m.updated_at, m.deleted_at
            FROM merchants m
            JOIN merchant_memberships as mm ON mm.merchant_id = m.id
            WHERE m.id = $1
              AND mm.user_id = $2
              AND m.deleted_at IS NULL
            "#,
            merchant_id,
            user_id
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| super::map_sqlx_error(e, None))
    }

    async fn create_with_owner(
        &self,
        user_id: &str,
        merchant: Merchant,
    ) -> Result<Merchant, CoreRepositoryError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| super::map_sqlx_error(e, None))?;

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

    async fn add_viewer(
        &self,
        merchant_id: &str,
        actor_user_id: &str,
        member_user_id: &str,
    ) -> Result<bool, CoreRepositoryError> {
        let result = sqlx::query!(
            r#"
            INSERT INTO merchant_memberships (merchant_id, user_id, role)
            SELECT m.id, target.id, 'viewer'
            FROM merchants AS m
            JOIN merchant_memberships AS actor ON actor.merchant_id = m.id
            JOIN users AS actor_user ON actor_user.id = actor.user_id
            JOIN users AS target ON target.id = $3
            WHERE m.id = $1
              AND actor.user_id = $2
              AND actor.role = 'owner'
              AND m.deleted_at IS NULL
              AND actor_user.deleted_at IS NULL
              AND target.deleted_at IS NULL
            "#,
            merchant_id,
            actor_user_id,
            member_user_id,
        )
        .execute(&self.pool)
        .await
        .map_err(|error| super::map_sqlx_error(error, Some("merchant_memberships_pkey")))?;

        Ok(result.rows_affected() == 1)
    }

    async fn remove_viewer(
        &self,
        merchant_id: &str,
        actor_user_id: &str,
        member_user_id: &str,
    ) -> Result<bool, CoreRepositoryError> {
        let result = sqlx::query!(
            r#"
            DELETE FROM merchant_memberships AS target
            USING merchants AS m, merchant_memberships AS actor, users AS actor_user
            WHERE target.merchant_id = $1
              AND target.user_id = $3
              AND target.role = 'viewer'
              AND m.id = target.merchant_id
              AND m.deleted_at IS NULL
              AND actor.merchant_id = m.id
              AND actor.user_id = $2
              AND actor.role = 'owner'
              AND actor_user.id = actor.user_id
              AND actor_user.deleted_at IS NULL
            "#,
            merchant_id,
            actor_user_id,
            member_user_id,
        )
        .execute(&self.pool)
        .await
        .map_err(|error| super::map_sqlx_error(error, None))?;

        Ok(result.rows_affected() == 1)
    }
}
