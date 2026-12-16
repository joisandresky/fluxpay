use chrono::Utc;
use fluxpay_core::{
    application::{errors::CoreRepositoryError, ports::webhook_repo::WebhookRepository},
    domain::webhook::{
        CreateWebhookEndpoint, UpdateWebhookEndpoint, WebhookAttemptDetails,
        WebhookDeliveryDetails, WebhookEndpointDetails, WebhookEndpointSecret,
    },
};
use sqlx::PgPool;
use ulid::Ulid;

use crate::{events::record_audit, ledger::db_error, security::secret_cipher::SecretCipher};

pub struct PgWebhookRepository {
    pool: PgPool,
    cipher: SecretCipher,
}

impl PgWebhookRepository {
    pub fn new(pool: PgPool, encryption_key: [u8; 32]) -> Self {
        Self::new_with_previous_keys(pool, encryption_key, &[])
    }

    pub fn new_with_previous_keys(
        pool: PgPool,
        encryption_key: [u8; 32],
        previous_keys: &[[u8; 32]],
    ) -> Self {
        Self {
            pool,
            cipher: SecretCipher::new_with_previous(encryption_key, previous_keys),
        }
    }
}

#[derive(sqlx::FromRow)]
struct EndpointRow {
    id: String,
    merchant_id: String,
    url: String,
    event_types: Vec<String>,
    enabled: bool,
    created_at: chrono::DateTime<chrono::Utc>,
    updated_at: Option<chrono::DateTime<chrono::Utc>>,
}

impl From<EndpointRow> for WebhookEndpointDetails {
    fn from(row: EndpointRow) -> Self {
        Self {
            id: row.id,
            merchant_id: row.merchant_id,
            url: row.url,
            event_types: row.event_types,
            enabled: row.enabled,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

#[derive(sqlx::FromRow)]
struct DeliveryRow {
    id: String,
    endpoint_id: String,
    event_id: String,
    event_type: String,
    status: String,
    attempts: i32,
    last_status_code: Option<i32>,
    last_error: Option<String>,
    created_at: chrono::DateTime<chrono::Utc>,
    updated_at: chrono::DateTime<chrono::Utc>,
    delivered_at: Option<chrono::DateTime<chrono::Utc>>,
}

impl From<DeliveryRow> for WebhookDeliveryDetails {
    fn from(row: DeliveryRow) -> Self {
        Self {
            id: row.id,
            endpoint_id: row.endpoint_id,
            event_id: row.event_id,
            event_type: row.event_type,
            status: row.status,
            attempts: row.attempts,
            last_status_code: row.last_status_code,
            last_error: row.last_error,
            created_at: row.created_at,
            updated_at: row.updated_at,
            delivered_at: row.delivered_at,
        }
    }
}

#[async_trait::async_trait]
impl WebhookRepository for PgWebhookRepository {
    async fn list_endpoints(
        &self,
        merchant_id: &str,
    ) -> Result<Vec<WebhookEndpointDetails>, CoreRepositoryError> {
        sqlx::query_as::<_, EndpointRow>(
            "SELECT id, merchant_id, url, event_types, enabled, created_at, updated_at
             FROM webhook_endpoints
             WHERE merchant_id = $1 AND deleted_at IS NULL
             ORDER BY created_at DESC, id DESC",
        )
        .bind(merchant_id)
        .fetch_all(&self.pool)
        .await
        .map(|rows| rows.into_iter().map(WebhookEndpointDetails::from).collect())
        .map_err(db_error)
    }

    async fn create_endpoint(
        &self,
        merchant_id: &str,
        request: &CreateWebhookEndpoint,
        secret: &str,
    ) -> Result<WebhookEndpointSecret, CoreRepositoryError> {
        let merchant_exists: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM merchants WHERE id = $1 AND deleted_at IS NULL)",
        )
        .bind(merchant_id)
        .fetch_one(&self.pool)
        .await
        .map_err(db_error)?;
        if !merchant_exists {
            return Err(CoreRepositoryError::NotFound);
        }
        let id = Ulid::generate().to_string();
        let ciphertext = self.cipher.encrypt(&id, secret.as_bytes())?;
        let row: EndpointRow = sqlx::query_as(
            "INSERT INTO webhook_endpoints (id, merchant_id, url, secret_ciphertext, event_types)
             VALUES ($1, $2, $3, $4, $5)
             RETURNING id, merchant_id, url, event_types, enabled, created_at, updated_at",
        )
        .bind(&id)
        .bind(merchant_id)
        .bind(&request.url)
        .bind(&ciphertext)
        .bind(&request.event_types)
        .fetch_one(&self.pool)
        .await
        .map_err(db_error)?;

        Ok(WebhookEndpointSecret {
            endpoint: row.into(),
            secret: secret.to_owned(),
        })
    }

    async fn update_endpoint(
        &self,
        merchant_id: &str,
        id: &str,
        request: &UpdateWebhookEndpoint,
    ) -> Result<Option<WebhookEndpointDetails>, CoreRepositoryError> {
        let row: Option<EndpointRow> = sqlx::query_as(
            "UPDATE webhook_endpoints
             SET url = COALESCE($3, url),
                 event_types = COALESCE($4, event_types),
                 enabled = COALESCE($5, enabled),
                 updated_at = now()
             WHERE merchant_id = $1 AND id = $2 AND deleted_at IS NULL
             RETURNING id, merchant_id, url, event_types, enabled, created_at, updated_at",
        )
        .bind(merchant_id)
        .bind(id)
        .bind(request.url.as_deref())
        .bind(request.event_types.as_deref())
        .bind(request.enabled)
        .fetch_optional(&self.pool)
        .await
        .map_err(db_error)?;
        Ok(row.map(WebhookEndpointDetails::from))
    }

    async fn delete_endpoint(
        &self,
        merchant_id: &str,
        id: &str,
    ) -> Result<bool, CoreRepositoryError> {
        let deleted = sqlx::query(
            "UPDATE webhook_endpoints
             SET enabled = false, deleted_at = now(), updated_at = now()
             WHERE merchant_id = $1 AND id = $2 AND deleted_at IS NULL",
        )
        .bind(merchant_id)
        .bind(id)
        .execute(&self.pool)
        .await
        .map_err(db_error)?
        .rows_affected()
            > 0;
        Ok(deleted)
    }

    async fn rotate_secret(
        &self,
        merchant_id: &str,
        id: &str,
        secret: &str,
    ) -> Result<Option<WebhookEndpointSecret>, CoreRepositoryError> {
        let ciphertext = self.cipher.encrypt(id, secret.as_bytes())?;
        let row: Option<EndpointRow> = sqlx::query_as(
            "UPDATE webhook_endpoints
             SET secret_ciphertext = $3, updated_at = now()
             WHERE merchant_id = $1 AND id = $2 AND deleted_at IS NULL
             RETURNING id, merchant_id, url, event_types, enabled, created_at, updated_at",
        )
        .bind(merchant_id)
        .bind(id)
        .bind(&ciphertext)
        .fetch_optional(&self.pool)
        .await
        .map_err(db_error)?;
        Ok(row.map(|row| WebhookEndpointSecret {
            endpoint: row.into(),
            secret: secret.to_owned(),
        }))
    }

    async fn list_deliveries(
        &self,
        merchant_id: &str,
        endpoint_id: Option<&str>,
        event_type: Option<&str>,
    ) -> Result<Vec<WebhookDeliveryDetails>, CoreRepositoryError> {
        sqlx::query_as::<_, DeliveryRow>(
            "SELECT id, endpoint_id, event_id, event_type, status, attempts,
                    last_status_code, last_error, created_at, updated_at, delivered_at
             FROM webhook_deliveries
             WHERE merchant_id = $1
               AND ($2::text IS NULL OR endpoint_id = $2)
               AND ($3::text IS NULL OR event_type = $3)
             ORDER BY created_at DESC, id DESC
             LIMIT 500",
        )
        .bind(merchant_id)
        .bind(endpoint_id)
        .bind(event_type)
        .fetch_all(&self.pool)
        .await
        .map(|rows| rows.into_iter().map(WebhookDeliveryDetails::from).collect())
        .map_err(db_error)
    }

    async fn find_delivery(
        &self,
        merchant_id: &str,
        id: &str,
    ) -> Result<Option<WebhookDeliveryDetails>, CoreRepositoryError> {
        sqlx::query_as::<_, DeliveryRow>(
            "SELECT id, endpoint_id, event_id, event_type, status, attempts,
                    last_status_code, last_error, created_at, updated_at, delivered_at
             FROM webhook_deliveries WHERE merchant_id = $1 AND id = $2",
        )
        .bind(merchant_id)
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map(|row| row.map(WebhookDeliveryDetails::from))
        .map_err(db_error)
    }

    async fn list_attempts(
        &self,
        merchant_id: &str,
        delivery_id: &str,
    ) -> Result<Vec<WebhookAttemptDetails>, CoreRepositoryError> {
        sqlx::query_as::<
            _,
            (
                String,
                String,
                i32,
                String,
                Option<i32>,
                Option<String>,
                Option<i32>,
                chrono::DateTime<chrono::Utc>,
            ),
        >(
            "SELECT wa.id, wa.delivery_id, wa.attempt_no, wa.outcome, wa.status_code,
                    wa.error, wa.duration_ms, wa.created_at
             FROM webhook_delivery_attempts wa
             JOIN webhook_deliveries wd ON wd.id = wa.delivery_id
             WHERE wd.merchant_id = $1 AND wd.id = $2
             ORDER BY wa.attempt_no DESC, wa.created_at DESC",
        )
        .bind(merchant_id)
        .bind(delivery_id)
        .fetch_all(&self.pool)
        .await
        .map(|rows| {
            rows.into_iter()
                .map(
                    |(
                        id,
                        delivery_id,
                        attempt_no,
                        outcome,
                        status_code,
                        error,
                        duration_ms,
                        created_at,
                    )| WebhookAttemptDetails {
                        id,
                        delivery_id,
                        attempt_no,
                        outcome,
                        status_code,
                        error,
                        duration_ms,
                        created_at,
                    },
                )
                .collect()
        })
        .map_err(db_error)
    }

    async fn replay_delivery(
        &self,
        merchant_id: &str,
        id: &str,
    ) -> Result<Option<WebhookDeliveryDetails>, CoreRepositoryError> {
        let mut tx = self.pool.begin().await.map_err(db_error)?;
        let row: Option<DeliveryRow> = sqlx::query_as(
            "SELECT id, endpoint_id, event_id, event_type, status, attempts,
                    last_status_code, last_error, created_at, updated_at, delivered_at
             FROM webhook_deliveries WHERE merchant_id = $1 AND id = $2 FOR UPDATE",
        )
        .bind(merchant_id)
        .bind(id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_error)?;
        let Some(_) = row else {
            return Ok(None);
        };
        sqlx::query(
            "UPDATE webhook_deliveries
             SET status = 'PENDING', updated_at = now()
             WHERE id = $1",
        )
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
        sqlx::query(
            "INSERT INTO jobs (id, kind, logical_id, state, attempts, available_at)
             VALUES ($1, 'WEBHOOK_DELIVERY', $2, 'READY', 0, now())
             ON CONFLICT (kind, logical_id) DO UPDATE
             SET state = 'READY', attempts = 0, available_at = now(),
                 lease_token = NULL, lease_until = NULL, last_error = NULL, updated_at = now()",
        )
        .bind(Ulid::generate().to_string())
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
        record_audit(
            &mut tx,
            "MERCHANT",
            Some(merchant_id),
            "webhook_delivery.replayed",
            Some("webhook_delivery"),
            Some(id),
            None,
            serde_json::json!({"merchant_id": merchant_id}),
        )
        .await?;

        let updated: DeliveryRow = sqlx::query_as(
            "SELECT id, endpoint_id, event_id, event_type, status, attempts,
                    last_status_code, last_error, created_at, updated_at, delivered_at
             FROM webhook_deliveries WHERE id = $1",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_error)?;
        tx.commit().await.map_err(db_error)?;
        Ok(Some(updated.into()))
    }
    async fn send_test_delivery(
        &self,
        merchant_id: &str,
        endpoint_id: &str,
        actor_id: Option<&str>,
    ) -> Result<Option<WebhookDeliveryDetails>, CoreRepositoryError> {
        let mut tx = self.pool.begin().await.map_err(db_error)?;
        let endpoint: Option<(bool, Option<chrono::DateTime<Utc>>)> = sqlx::query_as(
            "SELECT enabled, deleted_at FROM webhook_endpoints
             WHERE merchant_id = $1 AND id = $2 FOR UPDATE",
        )
        .bind(merchant_id)
        .bind(endpoint_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_error)?;
        let Some((enabled, deleted_at)) = endpoint else {
            return Ok(None);
        };
        if !enabled || deleted_at.is_some() {
            return Err(CoreRepositoryError::StateConflict);
        }
        let event_id = Ulid::generate().to_string();
        let delivery_id = Ulid::generate().to_string();
        let payload = serde_json::json!({
            "test": true,
            "message": "FluxPay sandbox webhook test event",
            "endpoint_id": endpoint_id,
            "merchant_id": merchant_id,
            "sent_at": Utc::now(),
        });
        sqlx::query(
            "INSERT INTO outbox_events
             (id, merchant_id, aggregate_type, aggregate_id, aggregate_version, event_type, payload, published_at)
             VALUES ($1, $2, 'webhook_test', $1, 1, 'webhook.test', $3, now())",
        )
        .bind(&event_id)
        .bind(merchant_id)
        .bind(&payload)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
        let row: DeliveryRow = sqlx::query_as(
            "INSERT INTO webhook_deliveries
             (id, endpoint_id, merchant_id, event_id, event_type, payload)
             VALUES ($1, $2, $3, $4, 'webhook.test', $5)
             RETURNING id, endpoint_id, event_id, event_type, status, attempts,
                       last_status_code, last_error, created_at, updated_at, delivered_at",
        )
        .bind(&delivery_id)
        .bind(endpoint_id)
        .bind(merchant_id)
        .bind(&event_id)
        .bind(&payload)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_error)?;
        sqlx::query(
            "INSERT INTO jobs (id, kind, logical_id, state, available_at)
             VALUES ($1, 'WEBHOOK_DELIVERY', $2, 'READY', now())
             ON CONFLICT (kind, logical_id) DO NOTHING",
        )
        .bind(Ulid::generate().to_string())
        .bind(&delivery_id)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
        record_audit(
            &mut tx,
            "MERCHANT",
            actor_id,
            "webhook.test_sent",
            Some("webhook_endpoint"),
            Some(endpoint_id),
            None,
            serde_json::json!({"delivery_id": delivery_id, "event_id": event_id}),
        )
        .await?;
        tx.commit().await.map_err(db_error)?;
        Ok(Some(row.into()))
    }
}
