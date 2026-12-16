use axum::{
    Router,
    extract::Request,
    http::{Method, StatusCode},
    middleware::{self, Next},
    response::IntoResponse,
    routing::get,
};
use fluxpay_core::domain::payment::PaymentClosure;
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
            "capabilities": [{"method": "CARD_TEST", "capture_mode": "AUTOMATIC"}, {"method": "CARD_TEST", "capture_mode": "MANUAL"}],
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

async fn mock_store(pool: &PgPool) -> PgPool {
    sqlx::query("CREATE SCHEMA psp")
        .execute(pool)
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

    psp_pool
}

#[sqlx::test(migrations = "../../migrations")]
async fn inquires_after_lost_charge_response_and_fences_old_lease(pool: PgPool) {
    seed_intent(&pool).await;

    let psp_pool = mock_store(&pool).await;

    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let app = fluxpay_mock_psp::router(psp_pool.clone(), TOKEN, None)
        .unwrap()
        .layer(middleware::from_fn(
            |request: Request, next: Next| async move {
                let method = request.method().clone();
                let response = next.run(request).await;
                if method == Method::POST {
                    assert_eq!(response.status(), StatusCode::CREATED);
                    return StatusCode::GATEWAY_TIMEOUT.into_response();
                }
                response
            },
        ));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let jobs = PgProviderJobs::new(pool.clone());
    let config = routing(1, &origin, true);
    sqlx::query("ALTER TABLE provider_jobs ADD CONSTRAINT force_enqueue_rollback CHECK (FALSE)")
        .execute(&pool)
        .await
        .unwrap();
    assert!(
        jobs.enqueue_payment(&config, "merchant", "intent")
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
        jobs.enqueue_payment(&config, "merchant", "intent"),
        jobs.enqueue_payment(&config, "merchant", "intent"),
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
    assert!(worker.dispatch(&config, &first).await.is_none());
    assert!(jobs.finish(&first, None).await.unwrap());

    assert!(jobs.claim().await.unwrap().is_none());
    sqlx::query("UPDATE provider_jobs SET available_at = now() WHERE operation_id = $1")
        .bind(&operation_id)
        .execute(&pool)
        .await
        .unwrap();

    let restarted = PgProviderJobs::new(pool.clone());
    let claim = restarted.claim().await.unwrap().unwrap();
    let changed_config = routing(2, &origin, false);
    let receipt = ProviderWorker::new()
        .unwrap()
        .dispatch(&changed_config, &claim)
        .await
        .unwrap();
    assert!(!jobs.finish(&first, Some(receipt)).await.unwrap());
    let receipt = worker.dispatch(&changed_config, &claim).await.unwrap();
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
async fn not_found_inquiry_keeps_payment_processing_and_reschedules(pool: PgPool) {
    seed_intent(&pool).await;
    let jobs = PgProviderJobs::new(pool.clone());
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let config = routing(
        1,
        &format!("http://{}", listener.local_addr().unwrap()),
        true,
    );
    let app = Router::new().route("/operations/{id}", get(|| async { StatusCode::NOT_FOUND }));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let worker = ProviderWorker::new().unwrap();
    let id = jobs
        .enqueue_payment(&config, "merchant", "intent")
        .await
        .unwrap();

    for _ in 0..7 {
        let job = jobs.claim().await.unwrap().unwrap();
        let receipt = worker.dispatch(&config, &job).await;
        assert!(receipt.is_none());
        assert!(jobs.finish(&job, receipt).await.unwrap());
        assert!(jobs.claim().await.unwrap().is_none());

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
            "READY".into(),
            "UNKNOWN".into(),
            "UNKNOWN".into(),
            "PROCESSING".into()
        )
    );
    assert!(
        jobs.enqueue_payment(&config, "merchant", "intent")
            .await
            .is_err()
    );

    server.abort();
}

#[sqlx::test(migrations = "../../migrations")]
async fn manual_capture_void_and_expiry(pool: PgPool) {
    seed_intent(&pool).await;
    sqlx::raw_sql(
        "UPDATE payment_intents SET capture_mode = 'MANUAL';
         INSERT INTO payment_intents
             (id, merchant_id, order_ref, amount, currency, capture_mode, status, version, expires_at)
         VALUES ('void', 'merchant', 'void', 1000, 'IDR', 'MANUAL', 'REQUIRES_PAYMENT', 1, now() + interval '1 hour'),
                ('expire', 'merchant', 'expire', 1000, 'IDR', 'MANUAL', 'REQUIRES_PAYMENT', 1, now() + interval '1 hour'),
                ('expire-auth', 'merchant', 'expire-auth', 1000, 'IDR', 'MANUAL', 'REQUIRES_PAYMENT', 1, now() + interval '1 hour');"
    ).execute(&pool).await.unwrap();

    let psp_pool = mock_store(&pool).await;
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let config = routing(
        1,
        &format!("http://{}", listener.local_addr().unwrap()),
        true,
    );
    let app = fluxpay_mock_psp::router(psp_pool.clone(), TOKEN, None).unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let jobs = PgProviderJobs::new(pool.clone());
    let worker = ProviderWorker::new().unwrap();
    let run = async || {
        let job = jobs.claim().await.unwrap().unwrap();
        let receipt = worker.dispatch(&config, &job).await.unwrap();
        assert!(jobs.finish(&job, Some(receipt)).await.unwrap());
    };
    let status = async |id: &str| -> String {
        sqlx::query_scalar("SELECT status FROM payment_intents WHERE id = $1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    let expire_now = async |id: &str| {
        sqlx::query("UPDATE payment_intents SET expires_at = now() WHERE id = $1")
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
    };

    jobs.enqueue_payment(&config, "merchant", "intent")
        .await
        .unwrap();
    run().await;
    assert_eq!(status("intent").await, "AUTHORIZED");
    let (capture, void) = tokio::join!(
        jobs.enqueue_capture("merchant", "intent"),
        jobs.close_payment("merchant", "intent", PaymentClosure::Cancel),
    );
    let void = void.unwrap();
    assert_ne!(capture.is_ok(), void.is_some());
    run().await;
    assert_eq!(
        status("intent").await,
        if capture.is_ok() {
            "SUCCEEDED"
        } else {
            "CANCELED"
        }
    );

    jobs.enqueue_payment(&config, "merchant", "void")
        .await
        .unwrap();
    run().await;
    assert!(
        jobs.close_payment("merchant", "void", PaymentClosure::Cancel)
            .await
            .unwrap()
            .is_some()
    );
    run().await;
    assert_eq!(status("void").await, "CANCELED");

    jobs.enqueue_payment(&config, "merchant", "expire")
        .await
        .unwrap();
    run().await;
    let capture_id = jobs.enqueue_capture("merchant", "expire").await.unwrap();
    let job = jobs.claim().await.unwrap().unwrap();
    assert!(worker.dispatch(&config, &job).await.is_some());
    assert!(jobs.finish(&job, None).await.unwrap());
    expire_now("expire").await;
    assert!(
        jobs.close_payment("merchant", "expire", PaymentClosure::Expire)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(status("expire").await, "PROCESSING");
    sqlx::query("UPDATE provider_jobs SET available_at = now() WHERE operation_id = $1")
        .bind(capture_id)
        .execute(&pool)
        .await
        .unwrap();
    run().await;
    assert_eq!(status("expire").await, "SUCCEEDED");

    jobs.enqueue_payment(&config, "merchant", "expire-auth")
        .await
        .unwrap();
    expire_now("expire-auth").await;
    assert!(
        jobs.close_payment("merchant", "expire-auth", PaymentClosure::Expire)
            .await
            .unwrap()
            .is_none()
    );
    run().await;
    assert_eq!(status("expire-auth").await, "PROCESSING");
    run().await;
    assert_eq!(status("expire-auth").await, "EXPIRED");

    let children: i64 =
        sqlx::query_scalar("SELECT count(*) FROM operations WHERE authorization_ref IS NOT NULL")
            .fetch_one(&psp_pool)
            .await
            .unwrap();
    assert_eq!(children, 4);
    server.abort();
}
