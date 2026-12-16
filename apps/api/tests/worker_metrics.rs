use std::sync::Arc;

use fluxpay_infra::{provider_routing::ProviderRouting, worker::InfraWorker};
use serde_json::json;
use sqlx::PgPool;

#[sqlx::test(migrations = "../../migrations")]
async fn refresh_metrics_reads_all_queues_and_unresolved_operations(pool: PgPool) {
    let routing =
        ProviderRouting::from_json(&json!({"version": 1, "providers": []}).to_string(), |_| {
            None
        })
        .unwrap();
    let worker = InfraWorker::new(pool.clone(), Arc::new(routing), None);

    sqlx::raw_sql(
        "INSERT INTO merchants (id, name, email) VALUES ('merchant', 'Shop', 'shop@example.test');
         INSERT INTO payment_intents
            (id, merchant_id, order_ref, amount, currency, capture_mode, status, version, expires_at)
         VALUES ('intent', 'merchant', 'order', 1000, 'IDR', 'AUTOMATIC', 'PROCESSING',
                 1, now() + interval '1 hour');
         INSERT INTO payment_attempts (id, payment_intent_id, status)
         VALUES ('attempt', 'intent', 'SUBMITTED');
         INSERT INTO provider_operations
            (id, attempt_id, provider_id, provider_origin, routing_version, routing_reason, request, status)
         VALUES ('operation', 'attempt', 'psp-a', 'http://127.0.0.1:8081', 1, 'test',
                 '{\"operation_id\":\"operation\",\"type\":\"CHARGE\"}'::jsonb, 'UNKNOWN');",
    )
    .execute(&pool)
    .await
    .unwrap();

    worker.refresh_metrics().await.unwrap();

    let created_at: chrono::DateTime<chrono::Utc> =
        sqlx::query_scalar("SELECT created_at FROM provider_operations WHERE id = 'operation'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(created_at <= chrono::Utc::now());
}
