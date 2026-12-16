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

const SERVICE: &str = "settlement-test-provider-service-token";
const OPERATOR: &str = "settlement-test-provider-operator-token";
const ENC: [u8; 32] = [7; 32];

fn routing(origin: &str) -> ProviderRouting {
    ProviderRouting::from_json(
        &json!({"version":1,"providers":[{
            "id":"psp-a","base_url":origin,"enabled":true,"priority":1,
            "token_env":"SETTLE_SERVICE_TOKEN_ENV",
            "operator_token_env":"SETTLE_OPERATOR_TOKEN_ENV",
            "capabilities":[{"method":"CARD_TEST","capture_mode":"AUTOMATIC"}]
        }]})
        .to_string(),
        |name| match name {
            "SETTLE_SERVICE_TOKEN_ENV" => Some(SERVICE.into()),
            "SETTLE_OPERATOR_TOKEN_ENV" => Some(OPERATOR.into()),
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
    psp.clone()
        .oneshot(
            Request::post("/admin/faults")
                .header(header::AUTHORIZATION, format!("Bearer {OPERATOR}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"scenario": scenario}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap()
        .status()
}

async fn create_payment(app: &Router, token: &str, order_ref: &str, amount: i64) -> String {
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
    created["data"]["id"].as_str().unwrap().to_owned()
}

async fn process_provider_jobs(
    jobs: &PgProviderJobs,
    routing: &ProviderRouting,
    worker: &ProviderWorker,
) {
    while let Some(job) = jobs.claim().await.unwrap() {
        let receipt = worker.dispatch(routing, &job).await;
        assert!(jobs.finish(&job, receipt).await.unwrap());
    }
}

async fn capture(
    app: &Router,
    token: &str,
    jobs: &PgProviderJobs,
    routing: &ProviderRouting,
    worker: &ProviderWorker,
    order_ref: &str,
    amount: i64,
) -> String {
    let payment_id = create_payment(app, token, order_ref, amount).await;
    jobs.enqueue_payment(routing, "merchant", &payment_id)
        .await
        .unwrap();
    process_provider_jobs(jobs, routing, worker).await;
    payment_id
}

async fn balances(app: &Router, token: &str) -> Value {
    let (status, body) = api_request(
        app,
        Method::GET,
        "/api/v1/balances",
        Some(token),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    body["data"].clone()
}

#[sqlx::test(migrations = "../../migrations")]
async fn settlement_fee_payout_and_post_settlement_refund(pool: PgPool) {
    sqlx::raw_sql(
        "INSERT INTO users (id, email, password_hash) VALUES ('owner', 'owner@example.test', 'fixture');
         INSERT INTO merchants (id, name, email) VALUES
           ('merchant', 'Shop', 'shop@example.test'), ('other', 'Other', 'other@example.test');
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
        200,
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
            vec!["balances:read".into(), "payouts:read".into()],
        )
        .await
        .unwrap();
    let provider_routing = routing(&origin);
    let jobs = PgProviderJobs::new(pool.clone());
    let provider_worker = ProviderWorker::new().unwrap();
    let infra = InfraWorker::new(pool.clone(), Arc::new(routing(&origin)), Some(ENC));

    // T13 scenario: capture 150000, pre-settlement refund 50000, fee 200 bps, settle 100000, payout 98000.
    let payment_id = capture(
        &app,
        &token,
        &jobs,
        &provider_routing,
        &provider_worker,
        "order-settle",
        150_000,
    )
    .await;
    let (status, refund) = api_request(
        &app,
        Method::POST,
        &format!("/api/v1/payments/{payment_id}/refunds"),
        Some(&token),
        Some("pre-refund"),
        Some(json!({"amount":50000})),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    process_provider_jobs(&jobs, &provider_routing, &provider_worker).await;
    assert_eq!(
        api_request(
            &app,
            Method::GET,
            &format!("/api/v1/refunds/{}", refund["data"]["id"].as_str().unwrap()),
            Some(&token),
            None,
            None,
        )
        .await
        .1["data"]["status"],
        "SUCCEEDED"
    );

    infra.reconcile_reports().await.unwrap();
    let settlement: (String, i32, i64, String) =
        sqlx::query_as("SELECT status, fee_bps, net_amount, provider_id FROM settlements")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        settlement,
        ("REQUESTED".into(), 200, 98_000, "psp-a".into())
    );
    let settlement_id: String = sqlx::query_scalar("SELECT id FROM settlements")
        .fetch_one(&pool)
        .await
        .unwrap();
    let allocation_state: String = sqlx::query_scalar(
        "SELECT settlement_state FROM capture_allocations WHERE payment_intent_id = $1",
    )
    .bind(&payment_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(allocation_state, "SETTLEMENT_REQUESTED");

    process_provider_jobs(&jobs, &provider_routing, &provider_worker).await;
    let (status, detail) = api_request(
        &app,
        Method::GET,
        &format!("/api/v1/settlements/{settlement_id}"),
        Some(&token),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail["data"]["status"], "SUCCEEDED");
    assert_eq!(detail["data"]["eligible_amount"], 100_000);
    assert_eq!(detail["data"]["fee_amount"], 2_000);
    assert_eq!(detail["data"]["net_amount"], 98_000);
    assert_eq!(detail["data"]["items"].as_array().unwrap().len(), 1);
    assert_eq!(detail["data"]["items"][0]["gross_amount"], 150_000);
    assert_eq!(
        detail["data"]["items"][0]["refunded_before_settlement"],
        50_000
    );
    assert_eq!(
        api_request(
            &app,
            Method::GET,
            &format!("/api/v1/settlements/{settlement_id}"),
            Some(&other_token),
            None,
            None,
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );

    let after_settlement = balances(&app, &token).await;
    assert_eq!(after_settlement["pending"], 0);
    assert_eq!(after_settlement["available"], 98_000);
    assert_eq!(after_settlement["refund_reserved"], 0);
    assert_eq!(after_settlement["payout_reserved"], 0);
    let cash: i64 = sqlx::query_scalar(
        "SELECT bp.balance FROM balance_projection bp JOIN ledger_accounts a ON a.id = bp.account_id
         WHERE a.account_type = 'SANDBOX_CASH'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let revenue: i64 = sqlx::query_scalar(
        "SELECT bp.balance FROM balance_projection bp JOIN ledger_accounts a ON a.id = bp.account_id
         WHERE a.account_type = 'FEE_REVENUE'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let clearing: i64 = sqlx::query_scalar(
        "SELECT bp.balance FROM balance_projection bp JOIN ledger_accounts a ON a.id = bp.account_id
         WHERE a.account_type = 'PSP_CLEARING'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((cash, revenue, clearing), (100_000, 2_000, 0));

    // Payout reservation, idempotency, and final accounting.
    let (status, payout) = api_request(
        &app,
        Method::POST,
        "/api/v1/payouts",
        Some(&token),
        Some("payout-1"),
        Some(json!({"amount":98000})),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let payout_id = payout["data"]["id"].as_str().unwrap().to_owned();
    let (status, replay) = api_request(
        &app,
        Method::POST,
        "/api/v1/payouts",
        Some(&token),
        Some("payout-1"),
        Some(json!({"amount":98000})),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(replay["data"]["id"], payout_id);
    let (status, conflict) = api_request(
        &app,
        Method::POST,
        "/api/v1/payouts",
        Some(&token),
        Some("payout-1"),
        Some(json!({"amount":97000})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(conflict["error"]["code"], "IDEMPOTENCY_CONFLICT");
    let (status, over) = api_request(
        &app,
        Method::POST,
        "/api/v1/payouts",
        Some(&token),
        Some("payout-over"),
        Some(json!({"amount":1})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(over["error"]["code"], "INSUFFICIENT_BALANCE");
    let reserved = balances(&app, &token).await;
    assert_eq!(reserved["available"], 0);
    assert_eq!(reserved["payout_reserved"], 98_000);

    process_provider_jobs(&jobs, &provider_routing, &provider_worker).await;
    let (status, payout_detail) = api_request(
        &app,
        Method::GET,
        &format!("/api/v1/payouts/{payout_id}"),
        Some(&token),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(payout_detail["data"]["status"], "SUCCEEDED");
    let final_balances = balances(&app, &token).await;
    assert_eq!(final_balances["pending"], 0);
    assert_eq!(final_balances["available"], 0);
    assert_eq!(final_balances["payout_reserved"], 0);
    let cash: i64 = sqlx::query_scalar(
        "SELECT bp.balance FROM balance_projection bp JOIN ledger_accounts a ON a.id = bp.account_id
         WHERE a.account_type = 'SANDBOX_CASH'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let revenue: i64 = sqlx::query_scalar(
        "SELECT bp.balance FROM balance_projection bp JOIN ledger_accounts a ON a.id = bp.account_id
         WHERE a.account_type = 'FEE_REVENUE'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((cash, revenue), (2_000, 2_000));
    let unbalanced: i64 = sqlx::query_scalar(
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
    assert_eq!(unbalanced, 0);
    assert_eq!(
        api_request(
            &app,
            Method::GET,
            "/api/v1/settlements",
            Some(&other_token),
            None,
            None
        )
        .await
        .1["data"]
            .as_array()
            .unwrap()
            .len(),
        0
    );

    // Definitive payout failure releases the reservation.
    let fail_payment = capture(
        &app,
        &token,
        &jobs,
        &provider_routing,
        &provider_worker,
        "order-payout-fail",
        10_000,
    )
    .await;
    assert_eq!(fail_payment.is_empty(), false);
    infra.reconcile_reports().await.unwrap();
    process_provider_jobs(&jobs, &provider_routing, &provider_worker).await;
    let available_before = balances(&app, &token).await["available"].as_i64().unwrap();
    assert_eq!(available_before, 9_800);
    assert_eq!(psp_fault(&psp, "FAIL_OPERATION").await, StatusCode::CREATED);
    let (status, failed_payout) = api_request(
        &app,
        Method::POST,
        "/api/v1/payouts",
        Some(&token),
        Some("payout-fail"),
        Some(json!({"amount":4000})),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let failed_payout_id = failed_payout["data"]["id"].as_str().unwrap().to_owned();
    let reserved_balances = balances(&app, &token).await;
    assert_eq!(reserved_balances["available"], 5_800);
    assert_eq!(reserved_balances["payout_reserved"], 4_000);
    process_provider_jobs(&jobs, &provider_routing, &provider_worker).await;
    assert_eq!(
        api_request(
            &app,
            Method::GET,
            &format!("/api/v1/payouts/{failed_payout_id}"),
            Some(&token),
            None,
            None,
        )
        .await
        .1["data"]["status"],
        "FAILED"
    );
    let released = balances(&app, &token).await;
    assert_eq!(released["available"], 9_800);
    assert_eq!(released["payout_reserved"], 0);

    // Drain the remaining available balance, then verify post-settlement refund rules.
    let (status, drain) = api_request(
        &app,
        Method::POST,
        "/api/v1/payouts",
        Some(&token),
        Some("payout-drain"),
        Some(json!({"amount":9800})),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let _ = drain;
    process_provider_jobs(&jobs, &provider_routing, &provider_worker).await;
    assert_eq!(balances(&app, &token).await["available"], 0);

    let post_payment = capture(
        &app,
        &token,
        &jobs,
        &provider_routing,
        &provider_worker,
        "order-post",
        150_000,
    )
    .await;
    infra.reconcile_reports().await.unwrap();
    process_provider_jobs(&jobs, &provider_routing, &provider_worker).await;
    let available = balances(&app, &token).await["available"].as_i64().unwrap();
    assert_eq!(available, 147_000);
    let (status, denied) = api_request(
        &app,
        Method::POST,
        &format!("/api/v1/payments/{post_payment}/refunds"),
        Some(&token),
        Some("post-full"),
        Some(json!({"amount":150000})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(denied["error"]["code"], "INSUFFICIENT_BALANCE");
    assert_eq!(balances(&app, &token).await["available"], 147_000);

    let (status, partial) = api_request(
        &app,
        Method::POST,
        &format!("/api/v1/payments/{post_payment}/refunds"),
        Some(&token),
        Some("post-partial"),
        Some(json!({"amount":100000})),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(partial["data"]["funding_bucket"], "POST_SETTLEMENT");
    let partial_balances = balances(&app, &token).await;
    assert_eq!(partial_balances["available"], 47_000);
    assert_eq!(partial_balances["refund_reserved"], 100_000);
    process_provider_jobs(&jobs, &provider_routing, &provider_worker).await;
    let after_partial = balances(&app, &token).await;
    assert_eq!(after_partial["available"], 47_000);
    assert_eq!(after_partial["refund_reserved"], 0);

    // Concurrent settlement scheduling creates one settlement and blocks new pre-settlement refunds.
    let race_payment = capture(
        &app,
        &token,
        &jobs,
        &provider_routing,
        &provider_worker,
        "order-settle-race",
        50_000,
    )
    .await;
    let (left_scan, right_scan) =
        tokio::join!(infra.reconcile_reports(), infra.reconcile_reports());
    left_scan.unwrap();
    right_scan.unwrap();
    let settlement_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM settlements s
         JOIN settlement_items i ON i.settlement_id = s.id
         JOIN capture_allocations a ON a.id = i.capture_id
         WHERE a.payment_intent_id = $1",
    )
    .bind(&race_payment)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(settlement_count, 1);
    let (status, blocked) = api_request(
        &app,
        Method::POST,
        &format!("/api/v1/payments/{race_payment}/refunds"),
        Some(&token),
        Some("race-pre-refund"),
        Some(json!({"amount":10000})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(blocked["error"]["code"], "STATE_CONFLICT");
    process_provider_jobs(&jobs, &provider_routing, &provider_worker).await;

    // Concurrent payout and post-settlement refund compete for the same available balance.
    let compete_payment = capture(
        &app,
        &token,
        &jobs,
        &provider_routing,
        &provider_worker,
        "order-compete",
        100_000,
    )
    .await;
    infra.reconcile_reports().await.unwrap();
    process_provider_jobs(&jobs, &provider_routing, &provider_worker).await;
    let available_before_race = balances(&app, &token).await["available"].as_i64().unwrap();
    let compete_path = format!("/api/v1/payments/{compete_payment}/refunds");
    let (payout_res, refund_res) = tokio::join!(
        api_request(
            &app,
            Method::POST,
            "/api/v1/payouts",
            Some(&token),
            Some("compete-payout"),
            Some(json!({"amount":100000})),
        ),
        api_request(
            &app,
            Method::POST,
            &compete_path,
            Some(&token),
            Some("compete-refund"),
            Some(json!({"amount":100000})),
        ),
    );
    let statuses = [payout_res.0, refund_res.0];
    assert!(statuses.contains(&StatusCode::ACCEPTED), "{statuses:?}");
    assert!(statuses.contains(&StatusCode::CONFLICT), "{statuses:?}");
    let after_race = balances(&app, &token).await;
    assert_eq!(
        after_race["available"].as_i64().unwrap(),
        available_before_race - 100_000
    );
    assert_eq!(
        after_race["payout_reserved"].as_i64().unwrap()
            + after_race["refund_reserved"].as_i64().unwrap(),
        100_000
    );

    server.abort();
}
