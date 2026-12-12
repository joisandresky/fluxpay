use fluxpay_infra::{
    provider_routing::ProviderRouting, provider_worker::ProviderWorker,
    repositories::pg_provider_jobs::PgProviderJobs,
};
use serde_json::{Value, json};
use sqlx::{PgPool, postgres::PgPoolOptions};
use tokio::net::TcpListener;

const TOKEN: &str = "sandbox-token-used-by-provider-test";

fn routing(version: u32, origin: &str, enabled: bool) -> ProviderRouting {
    ProviderRouting::from_json(
        &json!({"version": version, "providers": [{
            "id": "psp-a", "base_url": origin, "enabled": enabled, "priority": 10,
            "capabilities": [{"method": "CARD_TEST", "capture_mode": "AUTOMATIC"}],
            "token_env": "PSP_TEST_TOKEN"
        }]})
        .to_string(),
        |_| Some(TOKEN.into()),
    )
    .unwrap()
}

async fn seed_intent(pool: &PgPool) {
    sqlx::raw_sql(
        "INSERT INTO merchants (id, name, email) VALUES ('merchant', 'Shop', 'shop@test.example');
         INSERT INTO payment_intents
            (id, merchant_id, order_ref, amount, currency, capture_mode, status, version, expires_at)
         VALUES ('intent', 'merchant', 'order', 1000, 'IDR', 'AUTOMATIC', 'REQUIRES_PAYMENT',
                 1, now() + interval '1 hour');",
    )
    .execute(pool)
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn recovers_after_provider_commit_and_fences_expired_worker(pool: PgPool) {
    seed_intent(&pool).await;

    sqlx::query("CREATE SCHEMA psp")
        .execute(&pool)
        .await
        .unwrap();
    let psp_pool = PgPoolOptions::new()
        .connect_with(
            pool.connect_options()
                .as_ref()
                .clone()
                .options([("search_path", "psp")]),
        )
        .await
        .unwrap();
    sqlx::migrate!("../mock-psp/migrations")
        .run(&psp_pool)
        .await
        .unwrap();

    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let app = fluxpay_mock_psp::router(psp_pool.clone(), TOKEN).unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let jobs = PgProviderJobs::new(pool.clone());
    let config = routing(1, &origin, true);
    sqlx::query("ALTER TABLE provider_jobs ADD CONSTRAINT force_enqueue_rollback CHECK (FALSE)")
        .execute(&pool)
        .await
        .unwrap();
    assert!(
        jobs.enqueue_charge(&config, "merchant", "intent")
            .await
            .is_err()
    );
    let state: (String, i64, i64) = sqlx::query_as(
        "SELECT status, (SELECT count(*) FROM payment_attempts),
                (SELECT count(*) FROM provider_operations) FROM payment_intents",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(state, ("REQUIRES_PAYMENT".into(), 0, 0));
    sqlx::query("ALTER TABLE provider_jobs DROP CONSTRAINT force_enqueue_rollback")
        .execute(&pool)
        .await
        .unwrap();

    let (left, right) = tokio::join!(
        jobs.enqueue_charge(&config, "merchant", "intent"),
        jobs.enqueue_charge(&config, "merchant", "intent"),
    );
    let operation_id = match (left, right) {
        (Ok(id), Err(_)) | (Err(_), Ok(id)) => id,
        result => panic!("expected exactly one accepted charge: {result:?}"),
    };

    let worker = ProviderWorker::new().unwrap();
    let (left, right) = tokio::join!(jobs.claim(), jobs.claim());
    let first = match (left.unwrap(), right.unwrap()) {
        (Some(job), None) | (None, Some(job)) => job,
        _ => panic!("expected exactly one lease"),
    };
    let first_receipt = worker.dispatch(&config, &first).await.unwrap();

    // The PSP committed, but this worker died before recording the response.
    sqlx::query("UPDATE provider_jobs SET lease_until = now() WHERE operation_id = $1")
        .bind(&operation_id)
        .execute(&pool)
        .await
        .unwrap();
    assert!(!jobs.finish(&first, Some(first_receipt)).await.unwrap());

    let restarted = PgProviderJobs::new(pool.clone());
    let claim = restarted.claim().await.unwrap().unwrap();
    let changed_config = routing(2, &origin, false);
    let receipt = ProviderWorker::new()
        .unwrap()
        .dispatch(&changed_config, &claim)
        .await
        .unwrap();
    assert!(restarted.finish(&claim, Some(receipt)).await.unwrap());

    let result: (String, String, String, i64, String, Value) = sqlx::query_as(
        "SELECT job.state, op.provider_id, op.provider_ref, op.routing_version, intent.status, op.request
         FROM provider_jobs job JOIN provider_operations op ON op.id = job.operation_id
         JOIN payment_attempts attempt ON attempt.id = op.attempt_id
         JOIN payment_intents intent ON intent.id = attempt.payment_intent_id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let psp_records: Vec<(String, String)> =
        sqlx::query_as("SELECT operation_id, provider_ref FROM operations")
            .fetch_all(&psp_pool)
            .await
            .unwrap();
    assert_eq!(psp_records, vec![(operation_id.clone(), result.2)]);
    assert_eq!(result.0, "DONE");
    assert_eq!(result.1, "psp-a");
    assert_eq!(result.3, 1);
    assert_eq!(result.4, "SUCCEEDED");
    assert_eq!(result.5["operation_id"], operation_id);
    assert!(restarted.claim().await.unwrap().is_none());

    server.abort();
}

#[sqlx::test(migrations = "../../migrations")]
async fn unknown_result_keeps_payment_processing_after_retry_budget(pool: PgPool) {
    seed_intent(&pool).await;
    let jobs = PgProviderJobs::new(pool.clone());
    let config = routing(1, "http://127.0.0.1:8081", true);
    let id = jobs
        .enqueue_charge(&config, "merchant", "intent")
        .await
        .unwrap();

    for _ in 0..5 {
        let job = jobs.claim().await.unwrap().unwrap();
        assert!(jobs.finish(&job, None).await.unwrap());

        sqlx::query("UPDATE provider_jobs SET available_at = now() WHERE operation_id = $1")
            .bind(&id)
            .execute(&pool)
            .await
            .unwrap();
    }

    let result: (String, String, String, String) = sqlx::query_as(
        "SELECT job.state, op.status, attempt.status, intent.status
         FROM provider_jobs job JOIN provider_operations op ON op.id = job.operation_id
         JOIN payment_attempts attempt ON attempt.id = op.attempt_id
         JOIN payment_intents intent ON intent.id = attempt.payment_intent_id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        result,
        (
            "DEAD".into(),
            "UNKNOWN".into(),
            "UNKNOWN".into(),
            "PROCESSING".into()
        )
    );
    assert!(jobs.claim().await.unwrap().is_none());
    assert!(
        jobs.enqueue_charge(&config, "merchant", "intent")
            .await
            .is_err()
    );
}
