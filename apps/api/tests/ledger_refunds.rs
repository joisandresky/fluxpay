use std::sync::Arc;

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header},
};
use fluxpay_api::{handlers::routes::build_routes, state::AppState};
use fluxpay_infra::{
    provider_routing::ProviderRouting, provider_worker::ProviderWorker,
    repositories::pg_provider_jobs::PgProviderJobs, worker::InfraWorker,
};
use serde_json::{Value, json};
use sqlx::{PgPool, postgres::PgPoolOptions};
use tokio::net::TcpListener;
use tower::ServiceExt;

const SERVICE: &str = "ledger-test-provider-service-token";
const OPERATOR: &str = "ledger-test-provider-operator-token";
const ENC: [u8; 32] = [5; 32];

fn routing(origin: &str) -> ProviderRouting {
    ProviderRouting::from_json(
        &json!({"version":1,"providers":[{
            "id":"psp-a","base_url":origin,"enabled":true,"priority":1,
            "token_env":"LEDGER_SERVICE_TOKEN_ENV",
            "operator_token_env":"LEDGER_OPERATOR_TOKEN_ENV",
            "capabilities":[{"method":"CARD_TEST","capture_mode":"AUTOMATIC"}]
        }]})
        .to_string(),
        |name| match name {
            "LEDGER_SERVICE_TOKEN_ENV" => Some(SERVICE.into()),
            "LEDGER_OPERATOR_TOKEN_ENV" => Some(OPERATOR.into()),
            _ => None,
        },
    )
    .unwrap()
}

async fn api_request(
    app: &Router,
    method: Method,
    path: &str,
    token: Option<&str>,
    idempotency_key: Option<&str>,
    payload: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(path);
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    if let Some(key) = idempotency_key {
        builder = builder.header("Idempotency-Key", key);
    }
    let body = match payload {
        Some(payload) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(payload.to_string())
        }
        None => Body::empty(),
    };
    let response = app
        .clone()
        .oneshot(builder.body(body).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 131072).await.unwrap();
    let value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    (status, value)
}

async fn psp_fault(psp: &Router, scenario: &str) -> StatusCode {
    let response = psp
        .clone()
        .oneshot(
            Request::post("/admin/faults")
                .header(header::AUTHORIZATION, format!("Bearer {OPERATOR}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"scenario": scenario}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    response.status()
}

async fn capture_payment(
    app: &Router,
    pool: &PgPool,
    token: &str,
    jobs: &PgProviderJobs,
    routing: &ProviderRouting,
    worker: &ProviderWorker,
    order_ref: &str,
    amount: i64,
) -> String {
    let (status, created) = api_request(
        app,
        Method::POST,
        "/api/v1/payments",
        Some(token),
        Some(&format!("{order_ref}-create")),
        Some(json!({
            "order_ref": order_ref,
            "amount": amount,
            "currency": "IDR",
            "capture_mode": "AUTOMATIC"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let payment_id = created["data"]["id"].as_str().unwrap().to_owned();
    jobs.enqueue_payment(routing, "merchant", &payment_id)
        .await
        .unwrap();
    while let Some(job) = jobs.claim().await.unwrap() {
        let receipt = worker.dispatch(routing, &job).await;
        assert!(jobs.finish(&job, receipt).await.unwrap());
    }
    let status: String = sqlx::query_scalar("SELECT status FROM payment_intents WHERE id = $1")
        .bind(&payment_id)
        .fetch_one(pool)
        .await
        .unwrap();
    assert_eq!(status, "SUCCEEDED");
    payment_id
}

async fn run_provider_job(
    jobs: &PgProviderJobs,
    routing: &ProviderRouting,
    worker: &ProviderWorker,
) {
    let job = jobs.claim().await.unwrap().unwrap();
    let receipt = worker.dispatch(routing, &job).await;
    assert!(jobs.finish(&job, receipt).await.unwrap());
}

#[sqlx::test(migrations = "../../migrations")]
async fn capture_refund_reservations_ledger_and_export(pool: PgPool) {
    sqlx::raw_sql(
        "INSERT INTO users (id, email, password_hash) VALUES ('owner', 'owner@example.test', 'fixture');
         INSERT INTO merchants (id, name, email) VALUES
           ('merchant', 'Shop', 'shop@example.test'),
           ('other', 'Other', 'other@example.test');
         INSERT INTO merchant_memberships (merchant_id, user_id, role) VALUES
           ('merchant', 'owner', 'owner'), ('other', 'owner', 'owner');
         CREATE SCHEMA psp;",
    )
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
    let psp = fluxpay_mock_psp::router(psp_pool.clone(), SERVICE, Some(OPERATOR)).unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let psp_router = psp.clone();
    let server = tokio::spawn(async move { axum::serve(listener, psp_router).await.unwrap() });

    let state = Arc::new(AppState::new_with_config(
        &pool,
        "test",
        Vec::new(),
        "http://127.0.0.1:8080",
        ENC,
        routing(&origin),
        0,
        Vec::new(),
        None,
    ));
    let app = build_routes(Vec::new()).with_state(state.clone());
    let scopes = vec![
        "payments:write".into(),
        "payments:read".into(),
        "refunds:read".into(),
        "refunds:write".into(),
        "balances:read".into(),
        "payouts:read".into(),
        "payouts:write".into(),
    ];
    let (_, token) = state
        .api_key_uc
        .create("merchant", "owner", scopes)
        .await
        .unwrap();
    let (_, other_token) = state
        .api_key_uc
        .create(
            "other",
            "owner",
            vec!["refunds:read".into(), "balances:read".into()],
        )
        .await
        .unwrap();
    let provider_routing = routing(&origin);
    let jobs = PgProviderJobs::new(pool.clone());
    let worker = ProviderWorker::new().unwrap();

    let payment_id = capture_payment(
        &app,
        &pool,
        &token,
        &jobs,
        &provider_routing,
        &worker,
        "order-refund",
        150_000,
    )
    .await;

    let allocation: (i64, String) = sqlx::query_as(
        "SELECT gross_amount, settlement_state FROM capture_allocations WHERE payment_intent_id = $1",
    )
    .bind(&payment_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(allocation, (150_000, "PENDING".into()));
    let (status, balances) = api_request(
        &app,
        Method::GET,
        "/api/v1/balances",
        Some(&token),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(balances["data"]["pending"], 150_000);
    assert_eq!(balances["data"]["available"], 0);
    assert_eq!(balances["data"]["refund_reserved"], 0);

    let balanced: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM (
            SELECT j.id FROM journals j JOIN ledger_entries e ON e.journal_id = j.id
            GROUP BY j.id
            HAVING COALESCE(SUM(e.amount) FILTER (WHERE e.direction = 'DEBIT'), 0)
                 <> COALESCE(SUM(e.amount) FILTER (WHERE e.direction = 'CREDIT'), 0)
         ) broken",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(balanced, 0);
    assert!(
        sqlx::query("UPDATE ledger_entries SET amount = amount + 1")
            .execute(&pool)
            .await
            .is_err()
    );

    let (status, refund) = api_request(
        &app,
        Method::POST,
        &format!("/api/v1/payments/{payment_id}/refunds"),
        Some(&token),
        Some("refund-1"),
        Some(json!({"amount":50000,"reason":"requested_by_customer"})),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(refund["data"]["status"], "REQUESTED");
    assert_eq!(refund["data"]["funding_bucket"], "PRE_SETTLEMENT");
    let refund_id = refund["data"]["id"].as_str().unwrap().to_owned();

    let (status, replay) = api_request(
        &app,
        Method::POST,
        &format!("/api/v1/payments/{payment_id}/refunds"),
        Some(&token),
        Some("refund-1"),
        Some(json!({"amount":50000,"reason":"requested_by_customer"})),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(replay["data"]["id"], refund_id);
    let (status, conflict) = api_request(
        &app,
        Method::POST,
        &format!("/api/v1/payments/{payment_id}/refunds"),
        Some(&token),
        Some("refund-1"),
        Some(json!({"amount":51000})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(conflict["error"]["code"], "IDEMPOTENCY_CONFLICT");

    let (_, balances) = api_request(
        &app,
        Method::GET,
        "/api/v1/balances",
        Some(&token),
        None,
        None,
    )
    .await;
    assert_eq!(balances["data"]["pending"], 100_000);
    assert_eq!(balances["data"]["refund_reserved"], 50_000);
    let pending_reserved: i64 = sqlx::query_scalar(
        "SELECT pending_reserved FROM capture_allocations WHERE payment_intent_id = $1",
    )
    .bind(&payment_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(pending_reserved, 50_000);

    run_provider_job(&jobs, &provider_routing, &worker).await;
    let (status, confirmed) = api_request(
        &app,
        Method::GET,
        &format!("/api/v1/refunds/{refund_id}"),
        Some(&token),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(confirmed["data"]["status"], "SUCCEEDED");
    let allocation: (i64, i64) = sqlx::query_as(
        "SELECT pending_reserved, refunded_before_settlement FROM capture_allocations WHERE payment_intent_id = $1",
    )
    .bind(&payment_id)
    .fetch_one(&pool)
    .await
    .map(|(pending, refunded): (i64, i64)| (pending, refunded))
    .unwrap();
    assert_eq!(allocation, (0, 50_000));
    let (_, balances) = api_request(
        &app,
        Method::GET,
        "/api/v1/balances",
        Some(&token),
        None,
        None,
    )
    .await;
    assert_eq!(balances["data"]["pending"], 100_000);
    assert_eq!(balances["data"]["refund_reserved"], 0);
    let clearing: i64 = sqlx::query_scalar(
        "SELECT bp.balance FROM balance_projection bp
         JOIN ledger_accounts a ON a.id = bp.account_id
         WHERE a.account_type = 'PSP_CLEARING' AND a.owner_id = 'psp-a'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(clearing, 100_000);

    let (status, list) = api_request(
        &app,
        Method::GET,
        &format!("/api/v1/refunds?payment_id={payment_id}"),
        Some(&token),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["data"].as_array().unwrap().len(), 1);
    assert_eq!(
        api_request(
            &app,
            Method::GET,
            &format!("/api/v1/refunds/{refund_id}"),
            Some(&other_token),
            None,
            None
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        api_request(
            &app,
            Method::GET,
            &format!("/api/v1/payments/{payment_id}"),
            Some(&other_token),
            None,
            None
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );

    // Concurrent over-refunds cannot exceed the captured amount.
    let race_payment = capture_payment(
        &app,
        &pool,
        &token,
        &jobs,
        &provider_routing,
        &worker,
        "order-race",
        150_000,
    )
    .await;
    let path = format!("/api/v1/payments/{race_payment}/refunds");
    let (left, right) = tokio::join!(
        api_request(
            &app,
            Method::POST,
            &path,
            Some(&token),
            Some("race-a"),
            Some(json!({"amount":100000}))
        ),
        api_request(
            &app,
            Method::POST,
            &path,
            Some(&token),
            Some("race-b"),
            Some(json!({"amount":100000}))
        ),
    );
    let statuses = [left.0, right.0];
    assert!(statuses.contains(&StatusCode::ACCEPTED));
    assert!(statuses.contains(&StatusCode::CONFLICT));
    let loser = if left.0 == StatusCode::CONFLICT {
        &left
    } else {
        &right
    };
    assert_eq!(loser.1["error"]["code"], "REFUND_EXCEEDS_CAPTURE");

    // Definitive provider failure releases the reservation once.
    let fail_payment = capture_payment(
        &app,
        &pool,
        &token,
        &jobs,
        &provider_routing,
        &worker,
        "order-fail",
        20_000,
    )
    .await;
    assert_eq!(psp_fault(&psp, "FAIL_OPERATION").await, StatusCode::CREATED);
    let (status, failed_refund) = api_request(
        &app,
        Method::POST,
        &format!("/api/v1/payments/{fail_payment}/refunds"),
        Some(&token),
        Some("refund-fail"),
        Some(json!({"amount":5000})),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let failed_refund_id = failed_refund["data"]["id"].as_str().unwrap().to_owned();
    run_provider_job(&jobs, &provider_routing, &worker).await;
    let (_, failed) = api_request(
        &app,
        Method::GET,
        &format!("/api/v1/refunds/{failed_refund_id}"),
        Some(&token),
        None,
        None,
    )
    .await;
    assert_eq!(failed["data"]["status"], "FAILED");
    let (_, balances) = api_request(
        &app,
        Method::GET,
        "/api/v1/balances",
        Some(&token),
        None,
        None,
    )
    .await;
    assert_eq!(balances["data"]["pending"], 100_000 + 50_000 + 20_000);
    assert_eq!(balances["data"]["refund_reserved"], 0); // race refund was confirmed during queue drain
    let fail_allocation: (i64, i64) = sqlx::query_as(
        "SELECT pending_reserved, refunded_before_settlement FROM capture_allocations WHERE payment_intent_id = $1",
    )
    .bind(&fail_payment)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(fail_allocation, (0, 0));

    // Unknown provider outcome retains the reservation and leaves the refund processing.
    let unknown_payment = capture_payment(
        &app,
        &pool,
        &token,
        &jobs,
        &provider_routing,
        &worker,
        "order-unknown",
        30_000,
    )
    .await;
    assert_eq!(psp_fault(&psp, "OUTAGE").await, StatusCode::CREATED);
    let (status, unknown_refund) = api_request(
        &app,
        Method::POST,
        &format!("/api/v1/payments/{unknown_payment}/refunds"),
        Some(&token),
        Some("refund-unknown"),
        Some(json!({"amount":7000})),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let unknown_id = unknown_refund["data"]["id"].as_str().unwrap().to_owned();
    run_provider_job(&jobs, &provider_routing, &worker).await;
    let (_, unknown) = api_request(
        &app,
        Method::GET,
        &format!("/api/v1/refunds/{unknown_id}"),
        Some(&token),
        None,
        None,
    )
    .await;
    assert_eq!(unknown["data"]["status"], "PROCESSING");
    let unknown_allocation: i64 = sqlx::query_scalar(
        "SELECT pending_reserved FROM capture_allocations WHERE payment_intent_id = $1",
    )
    .bind(&unknown_payment)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(unknown_allocation, 7000);

    // CSV export is tenant scoped, formula-safe and reports entries.
    let (status, csv) = api_request(
        &app,
        Method::GET,
        "/api/v1/ledger/export",
        Some(&token),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(csv.as_str().unwrap_or_default().is_empty());
    let response = app
        .clone()
        .oneshot(
            Request::get("/api/v1/ledger/export")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "text/csv; charset=utf-8"
    );
    let body = to_bytes(response.into_body(), 131072).await.unwrap();
    let csv = String::from_utf8(body.to_vec()).unwrap();
    assert!(csv.starts_with("entry_id,journal_id,source_type"));
    assert!(csv.contains("CAPTURE"));
    assert_eq!(
        fluxpay_core::utils::csv::escape_csv_cell("=SUM(A1)"),
        "'=SUM(A1)"
    );
    assert_eq!(
        fluxpay_core::utils::csv::escape_csv_cell("a,b\"c"),
        "\"a,b\"\"c\""
    );
    let other_export = app
        .clone()
        .oneshot(
            Request::get("/api/v1/ledger/export")
                .header(header::AUTHORIZATION, format!("Bearer {other_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(other_export.status(), StatusCode::OK);
    let other_body = to_bytes(other_export.into_body(), 131072).await.unwrap();
    assert_eq!(
        String::from_utf8(other_body.to_vec()).unwrap(),
        "entry_id,journal_id,source_type,source_id,posting_kind,account_type,direction,amount,currency,created_at\n"
    );
    let (_, other_balances) = api_request(
        &app,
        Method::GET,
        "/api/v1/balances",
        Some(&other_token),
        None,
        None,
    )
    .await;
    assert_eq!(other_balances["data"]["pending"], 0);
    assert_eq!(other_balances["data"]["available"], 0);

    // Idempotent backfill posts a capture journal for a pre-ledger captured intent.
    let legacy_ref = ulid::Ulid::generate().to_string();
    sqlx::query(
        "INSERT INTO payment_intents
           (id, merchant_id, order_ref, amount, currency, capture_mode, status, version, expires_at)
         VALUES ('legacy-intent', 'merchant', 'legacy-order', 4000, 'IDR', 'AUTOMATIC', 'SUCCEEDED', 2, now() + interval '1 hour')",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO payment_attempts (id, payment_intent_id, status) VALUES ('legacy-attempt', 'legacy-intent', 'CAPTURED')",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO provider_operations
           (id, attempt_id, provider_id, provider_origin, routing_version, routing_reason, request, status, provider_ref, provider_version)
         VALUES ('legacy-op', 'legacy-attempt', 'psp-a', $1, 1, 'legacy', $2, 'SUCCEEDED', $3, 1)",
    )
    .bind(&origin)
    .bind(json!({"operation_id":"legacy-op","type":"CHARGE","merchant_ref":"merchant","amount":4000,"currency":"IDR","method":"CARD_TEST"}))
    .bind(&legacy_ref)
    .execute(&pool)
    .await
    .unwrap();
    let infra = InfraWorker::new(pool.clone(), Arc::new(routing(&origin)), Some(ENC));
    assert_eq!(infra.backfill_captures().await.unwrap(), 1);
    assert_eq!(infra.backfill_captures().await.unwrap(), 0);
    let legacy_allocation: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM capture_allocations WHERE payment_intent_id = 'legacy-intent'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let legacy_journal: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM journals WHERE source_type = 'PAYMENT_ATTEMPT' AND source_id = 'legacy-attempt' AND posting_kind = 'CAPTURE'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((legacy_allocation, legacy_journal), (1, 1));

    server.abort();
}
