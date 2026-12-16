use std::{sync::Arc, time::Duration};

use axum::Router;
use fluxpay_api::{handlers::routes::build_routes, state::AppState};
use fluxpay_infra::{
    provider_routing::ProviderRouting,
    repositories::pg_provider_jobs::PgProviderJobs,
    worker::{DurableOutcome, InfraWorker},
};
use serde_json::{Value, json};
use sqlx::{PgPool, postgres::PgPoolOptions};
use tokio::net::TcpListener;
use tokio::task::JoinSet;

const TOKEN: &str = "multi-instance-service-token-0123456789abcdef";

fn routing() -> ProviderRouting {
    ProviderRouting::from_json(
        &json!({"version":1,"providers":[{
            "id":"psp-a","base_url":"http://127.0.0.1:9999","enabled":true,"priority":10,
            "token_env":"MULTI_TEST_TOKEN",
            "capabilities":[{"method":"CARD_TEST","capture_mode":"AUTOMATIC"}]
        }]})
        .to_string(),
        |name| (name == "MULTI_TEST_TOKEN").then(|| TOKEN.to_owned()),
    )
    .unwrap()
}

async fn spawn_api(pool: &PgPool) -> (String, tokio::task::JoinHandle<()>) {
    let state = Arc::new(AppState::new(
        pool,
        "test",
        Vec::new(),
        "http://127.0.0.1:8080",
        [7; 32],
        routing(),
    ));
    let app: Router = build_routes(Vec::new()).with_state(state);
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (origin, server)
}

#[sqlx::test(migrations = "../../migrations")]
async fn hundred_same_key_requests_across_two_api_instances_create_one_intent(pool: PgPool) {
    sqlx::raw_sql(
        "INSERT INTO users (id, email, password_hash) VALUES ('owner', 'owner@example.test', 'fixture');
         INSERT INTO merchants (id, name, email) VALUES ('merchant', 'Shop', 'shop@example.test');
         INSERT INTO merchant_memberships (merchant_id, user_id, role) VALUES ('merchant', 'owner', 'owner');",
    )
    .execute(&pool)
    .await
    .unwrap();
    let pool_two = PgPoolOptions::new()
        .max_connections(8)
        .connect_with(pool.connect_options().as_ref().clone())
        .await
        .unwrap();

    let state = Arc::new(AppState::new(
        &pool,
        "test",
        Vec::new(),
        "http://127.0.0.1:8080",
        [7; 32],
        routing(),
    ));
    let (_, token) = state
        .api_key_uc
        .create("merchant", "owner", vec!["payments:write".into()])
        .await
        .unwrap();

    let (origin_one, server_one) = spawn_api(&pool).await;
    let (origin_two, server_two) = spawn_api(&pool_two).await;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .no_proxy()
        .build()
        .unwrap();

    let payload = json!({
        "order_ref": "multi-order",
        "amount": 150000,
        "currency": "IDR",
        "capture_mode": "AUTOMATIC",
        "description": "two API instances"
    });
    let mut tasks = JoinSet::new();
    for index in 0..100 {
        let client = client.clone();
        let token = token.clone();
        let origin = if index % 2 == 0 {
            origin_one.clone()
        } else {
            origin_two.clone()
        };
        let payload = payload.clone();
        tasks.spawn(async move {
            let response = client
                .post(format!("{origin}/api/v1/payments"))
                .bearer_auth(token)
                .header("Idempotency-Key", "multi-same-key")
                .json(&payload)
                .send()
                .await
                .unwrap();
            let status = response.status().as_u16();
            let body: Value = response.json().await.unwrap();
            (status, body)
        });
    }
    let mut ids = std::collections::HashSet::new();
    let mut statuses = std::collections::HashSet::new();
    while let Some(result) = tasks.join_next().await {
        let (status, body) = result.unwrap();
        statuses.insert(status);
        assert_eq!(status, 201, "unexpected response: {body}");
        ids.insert(body["data"]["id"].as_str().unwrap().to_owned());
    }
    assert_eq!(statuses, std::collections::HashSet::from([201]));
    assert_eq!(ids.len(), 1);

    let counts: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM payment_intents WHERE merchant_id = 'merchant'),
                (SELECT count(*) FROM checkout_sessions),
                (SELECT count(*) FROM idempotency_records WHERE key = 'multi-same-key')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(counts, (1, 1, 1));

    // A different key for the same order is a conflict across instances.
    let duplicate_order = client
        .post(format!("{origin_two}/api/v1/payments"))
        .bearer_auth(&token)
        .header("Idempotency-Key", "multi-other-key")
        .json(&payload)
        .send()
        .await
        .unwrap();
    assert_eq!(duplicate_order.status().as_u16(), 409);
    assert_eq!(
        duplicate_order.json::<Value>().await.unwrap()["error"]["code"],
        "ORDER_ALREADY_EXISTS"
    );

    // Same key with a changed payload is an idempotency conflict across instances.
    let mut changed = payload.clone();
    changed["amount"] = json!(150001);
    let duplicate_key = client
        .post(format!("{origin_one}/api/v1/payments"))
        .bearer_auth(&token)
        .header("Idempotency-Key", "multi-same-key")
        .json(&changed)
        .send()
        .await
        .unwrap();
    assert_eq!(duplicate_key.status().as_u16(), 409);
    assert_eq!(
        duplicate_key.json::<Value>().await.unwrap()["error"]["code"],
        "IDEMPOTENCY_CONFLICT"
    );

    server_one.abort();
    server_two.abort();
}

#[sqlx::test(migrations = "../../migrations")]
async fn two_worker_instances_share_leases_and_fence_stale_completion(pool: PgPool) {
    sqlx::raw_sql(
        "INSERT INTO users (id, email, password_hash) VALUES ('owner', 'owner@example.test', 'fixture');
         INSERT INTO merchants (id, name, email) VALUES ('merchant', 'Shop', 'shop@example.test');
         INSERT INTO merchant_memberships (merchant_id, user_id, role) VALUES ('merchant', 'owner', 'owner');
         INSERT INTO payment_intents
           (id, merchant_id, order_ref, amount, currency, capture_mode, status, version, expires_at)
         VALUES ('intent-multi', 'merchant', 'order-multi', 1000, 'IDR', 'AUTOMATIC', 'REQUIRES_PAYMENT', 1, now() + interval '1 hour');",
    )
    .execute(&pool)
    .await
    .unwrap();
    let pool_two = PgPoolOptions::new()
        .max_connections(8)
        .connect_with(pool.connect_options().as_ref().clone())
        .await
        .unwrap();
    let config = routing();

    // Two provider queue instances compete for one durable provider operation.
    let jobs_one = PgProviderJobs::new(pool.clone());
    let jobs_two = PgProviderJobs::new(pool_two.clone());
    jobs_one
        .enqueue_payment(&config, "merchant", "intent-multi")
        .await
        .unwrap();
    let (left, right) = tokio::join!(jobs_one.claim(), jobs_two.claim());
    match (left.unwrap(), right.unwrap()) {
        (Some(_), None) | (None, Some(_)) => {}
        _other => panic!("expected exactly one provider lease across instances"),
    }

    // Durable jobs are claimed once each, and lease fencing prevents a stale worker from finishing.
    sqlx::raw_sql(
        "INSERT INTO jobs (id, kind, logical_id, state, available_at)
         VALUES ('job-multi-a', 'OUTBOX_FANOUT', 'logical-a', 'READY', now()),
                ('job-multi-b', 'OUTBOX_FANOUT', 'logical-b', 'READY', now());",
    )
    .execute(&pool)
    .await
    .unwrap();
    let routing_arc = Arc::new(routing());
    let worker_one = InfraWorker::new(pool.clone(), routing_arc.clone(), Some([9; 32]));
    let worker_two = InfraWorker::new(pool_two.clone(), routing_arc, Some([9; 32]));
    let (claim_one, claim_two) =
        tokio::join!(worker_one.claim_durable(), worker_two.claim_durable());
    let first = claim_one.unwrap().expect("first durable claim");
    let second = claim_two.unwrap().expect("second durable claim");
    assert_ne!(first.id, second.id);

    // Expire the first claim's lease; the other instance reclaims it with a new lease token.
    sqlx::query("UPDATE jobs SET lease_until = now() - interval '1 second' WHERE id = $1")
        .bind(&first.id)
        .execute(&pool)
        .await
        .unwrap();
    let reclaimed = worker_two.claim_durable().await.unwrap();
    let reclaimed = match reclaimed {
        Some(job) if job.id == first.id => job,
        Some(job) => {
            // The second worker might claim the other seeded job first depending on ordering;
            // release it and claim again until the expired first lease is reclaimed.
            worker_two
                .finish_durable(&job, DurableOutcome::Done)
                .await
                .unwrap();
            let next = worker_two
                .claim_durable()
                .await
                .unwrap()
                .expect("reclaimed lease");
            assert_eq!(next.id, first.id);
            next
        }
        None => panic!("expected expired lease to be reclaimed"),
    };
    assert_ne!(reclaimed.lease_token, first.lease_token);
    assert!(
        !worker_one
            .finish_durable(&first, DurableOutcome::Done)
            .await
            .unwrap()
    );
    assert!(
        worker_two
            .finish_durable(&reclaimed, DurableOutcome::Done)
            .await
            .unwrap()
    );
    assert!(
        worker_two
            .finish_durable(&second, DurableOutcome::Done)
            .await
            .unwrap()
    );
    let done: i64 = sqlx::query_scalar("SELECT count(*) FROM jobs WHERE state = 'DONE'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(done, 2);
}
