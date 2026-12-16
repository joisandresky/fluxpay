use std::sync::Arc;

use axum::{
    Router,
    body::{Body, to_bytes},
    extract::State,
    http::{HeaderMap, Method, Request, StatusCode, header},
    routing::post,
};
use chrono::Utc;
use fluxpay_api::{handlers::routes::build_routes, state::AppState};
use fluxpay_infra::{
    provider_routing::ProviderRouting, provider_worker::ProviderWorker,
    repositories::pg_provider_jobs::PgProviderJobs, worker::InfraWorker,
};
use serde_json::{Value, json};
use sqlx::{PgPool, postgres::PgPoolOptions};
use tokio::net::TcpListener;
use tokio::sync::Mutex;
use tower::ServiceExt;

const SERVICE: &str = "events-test-provider-service-token";
const OPERATOR: &str = "events-test-provider-operator-token";
const WEBHOOK_SECRET: &str = "events-test-webhook-secret-32-chars!!";
const ENC: [u8; 32] = [9; 32];

struct Received {
    event_id: String,
    signature_valid: bool,
    body: Vec<u8>,
}

struct Receiver {
    secret: String,
    fail_remaining: i32,
    requests: Vec<Received>,
}

async fn receiver_handler(
    State(state): State<Arc<Mutex<Receiver>>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> StatusCode {
    let mut guard = state.lock().await;
    let event_id = headers
        .get("fluxpay-event-id")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let timestamp = headers
        .get("fluxpay-timestamp")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<i64>().ok());
    let signature = headers
        .get("fluxpay-signature")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("v1="));
    let valid = timestamp
        .zip(signature)
        .is_some_and(|(timestamp, signature)| {
            fluxpay_infra::provider_callbacks::verify_signature(
                &guard.secret,
                timestamp,
                &body,
                signature,
            )
            .is_ok()
        });
    guard.requests.push(Received {
        event_id,
        signature_valid: valid,
        body: body.to_vec(),
    });
    if guard.fail_remaining > 0 {
        guard.fail_remaining -= 1;
        return StatusCode::INTERNAL_SERVER_ERROR;
    }
    StatusCode::OK
}

fn routing(origin: &str) -> ProviderRouting {
    ProviderRouting::from_json(
        &json!({"version":1,"providers":[{
            "id":"psp-a","base_url":origin,"enabled":true,"priority":1,
            "token_env":"EVENTS_SERVICE_TOKEN_ENV",
            "webhook_secret_env":"EVENTS_WEBHOOK_SECRET_ENV",
            "operator_token_env":"EVENTS_OPERATOR_TOKEN_ENV",
            "capabilities":[
                {"method":"CARD_TEST","capture_mode":"AUTOMATIC"},
                {"method":"CARD_TEST","capture_mode":"MANUAL"}
            ]
        }]})
        .to_string(),
        |name| match name {
            "EVENTS_SERVICE_TOKEN_ENV" => Some(SERVICE.into()),
            "EVENTS_WEBHOOK_SECRET_ENV" => Some(WEBHOOK_SECRET.into()),
            "EVENTS_OPERATOR_TOKEN_ENV" => Some(OPERATOR.into()),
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
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    (status, value)
}

async fn psp_request(
    psp: &Router,
    method: Method,
    path: &str,
    token: &str,
    payload: Option<Value>,
) -> StatusCode {
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"));
    let body = match payload {
        Some(payload) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(payload.to_string())
        }
        None => Body::empty(),
    };
    psp.clone()
        .oneshot(builder.body(body).unwrap())
        .await
        .unwrap()
        .status()
}

async fn drain(worker: &InfraWorker) {
    while worker.process_one_durable().await.unwrap() {}
}

#[sqlx::test(migrations = "../../migrations")]
async fn provider_inbox_outbox_and_signed_webhook_delivery(pool: PgPool) {
    sqlx::raw_sql(
        "INSERT INTO users (id, email, password_hash) VALUES ('owner', 'owner@example.test', 'fixture');
         INSERT INTO merchants (id, name, email) VALUES ('merchant', 'Shop', 'shop@example.test');
         INSERT INTO merchant_memberships (merchant_id, user_id, role) VALUES ('merchant', 'owner', 'owner');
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
    let psp_listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let psp_origin = format!("http://{}", psp_listener.local_addr().unwrap());
    let psp_server_router = psp.clone();
    let psp_server =
        tokio::spawn(async move { axum::serve(psp_listener, psp_server_router).await.unwrap() });

    let receiver_state = Arc::new(Mutex::new(Receiver {
        secret: WEBHOOK_SECRET.into(),
        fail_remaining: 2,
        requests: Vec::new(),
    }));
    let receiver_app = Router::new()
        .route("/hook", post(receiver_handler))
        .with_state(receiver_state.clone());
    let receiver_listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let receiver_origin = format!("http://{}", receiver_listener.local_addr().unwrap());
    let receiver_server =
        tokio::spawn(async move { axum::serve(receiver_listener, receiver_app).await.unwrap() });

    let state = Arc::new(AppState::new_with_config(
        &pool,
        "test",
        Vec::new(),
        "http://127.0.0.1:8080",
        ENC,
        routing(&psp_origin),
        0,
        vec![receiver_origin.clone()],
        None,
    ));
    let app = build_routes(Vec::new()).with_state(state.clone());
    let api_listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let api_origin = format!("http://{}", api_listener.local_addr().unwrap());
    let api_server_router = app.clone();
    let api_server =
        tokio::spawn(async move { axum::serve(api_listener, api_server_router).await.unwrap() });

    let (_, payments_token) = state
        .api_key_uc
        .create(
            "merchant",
            "owner",
            vec!["payments:write".into(), "payments:read".into()],
        )
        .await
        .unwrap();
    let (_, webhook_token) = state
        .api_key_uc
        .create("merchant", "owner", vec!["webhooks:manage".into()])
        .await
        .unwrap();

    let (status, created) = api_request(
        &app,
        Method::POST,
        "/api/v1/payments",
        Some(&payments_token),
        Some("events-create-1"),
        Some(json!({
            "order_ref":"event-order",
            "amount":150000,
            "currency":"IDR",
            "capture_mode":"AUTOMATIC"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let payment_id = created["data"]["id"].as_str().unwrap().to_owned();

    let outbox_created: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM outbox_events WHERE merchant_id = 'merchant' AND event_type = 'payment.created'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(outbox_created, 1);

    // Endpoint URL outside the allowlist is rejected; valid one returns a one-time secret.
    let (status, rejected) = api_request(
        &app,
        Method::POST,
        "/api/v1/webhook-endpoints",
        Some(&webhook_token),
        None,
        Some(json!({"url":"http://127.0.0.1:9/hook","event_types":["payment.succeeded"]})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(rejected["error"]["code"], "WEBHOOK_URL_NOT_ALLOWED");

    let (status, endpoint) = api_request(
        &app,
        Method::POST,
        "/api/v1/webhook-endpoints",
        Some(&webhook_token),
        None,
        Some(json!({
            "url":format!("{receiver_origin}/hook"),
            "event_types":["payment.succeeded","refund.succeeded"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert!(
        endpoint["data"]["secret"]
            .as_str()
            .unwrap()
            .starts_with("whsec_")
    );
    {
        let mut receiver = receiver_state.lock().await;
        receiver.secret = endpoint["data"]["secret"].as_str().unwrap().to_owned();
    }
    let (status, listed_endpoints) = api_request(
        &app,
        Method::GET,
        "/api/v1/webhook-endpoints",
        Some(&webhook_token),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(listed_endpoints["data"][0].get("secret").is_none());

    // Enqueue a provider charge, lose the provider response, then confirm through the signed callback inbox.
    let provider_routing = routing(&psp_origin);
    let jobs = PgProviderJobs::new(pool.clone());
    let operation_id = jobs
        .enqueue_payment(&provider_routing, "merchant", &payment_id)
        .await
        .unwrap();
    assert_eq!(
        psp_request(
            &psp,
            Method::POST,
            "/admin/faults",
            OPERATOR,
            Some(json!({"scenario":"LOST_RESPONSE","operation_id":operation_id})),
        )
        .await,
        StatusCode::CREATED
    );
    let provider_worker = ProviderWorker::new().unwrap();
    let job = jobs.claim().await.unwrap().unwrap();
    assert!(
        provider_worker
            .dispatch(&provider_routing, &job)
            .await
            .is_none()
    );
    assert!(jobs.finish(&job, None).await.unwrap());

    // Invalid provider signatures are rejected before persistence.
    let (status, invalid) = {
        let response = app
            .clone()
            .oneshot(
                Request::post("/api/v1/provider-webhooks/psp-a")
                    .header(header::CONTENT_TYPE, "application/json")
                    .header("x-psp-timestamp", Utc::now().timestamp().to_string())
                    .header("x-psp-signature", "v1=deadbeef")
                    .body(Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), 4096).await.unwrap();
        (status, serde_json::from_slice::<Value>(&body).unwrap())
    };
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(invalid["error"]["code"], "INVALID_PROVIDER_SIGNATURE");

    let callback_url = format!("{api_origin}/api/v1/provider-webhooks/psp-a");
    let delivered = fluxpay_mock_psp::callback::deliver_pending_callbacks(
        &psp_pool,
        &callback_url,
        "psp-a",
        WEBHOOK_SECRET,
    )
    .await
    .unwrap();
    assert_eq!(delivered, 1);

    let inbox: (i64, String) = sqlx::query_as("SELECT count(*), min(status) FROM inbox_events")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(inbox, (1, "RECEIVED".into()));

    let worker = InfraWorker::new(pool.clone(), Arc::new(routing(&psp_origin)), Some(ENC));
    drain(&worker).await;

    let payment: (String, i64) = sqlx::query_as(
        "SELECT intent.status, (SELECT count(*) FROM journals j JOIN ledger_entries e ON e.journal_id = j.id WHERE j.source_type = 'PAYMENT_ATTEMPT' AND j.posting_kind = 'CAPTURE')
         FROM payment_intents intent WHERE intent.id = $1",
    )
    .bind(&payment_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(payment, ("SUCCEEDED".into(), 2));
    let outbox_succeeded: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM outbox_events WHERE aggregate_id = $1 AND event_type = 'payment.succeeded'",
    )
    .bind(&payment_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(outbox_succeeded, 1);
    let inbox_status: String = sqlx::query_scalar("SELECT status FROM inbox_events LIMIT 1")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(inbox_status, "APPLIED");

    // Identical replay is acknowledged without duplicate work or state changes.
    let (provider_id, event_id, raw_payload, payload_hash): (String, String, Vec<u8>, Vec<u8>) =
        sqlx::query_as(
            "SELECT provider_id, event_id, raw_payload, payload_hash FROM inbox_events LIMIT 1",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
    let jobs_before: i64 = sqlx::query_scalar("SELECT count(*) FROM jobs")
        .fetch_one(&pool)
        .await
        .unwrap();
    let send_signed = |body: Vec<u8>, event_id: String| {
        let app = app.clone();
        async move {
            let timestamp = Utc::now().timestamp();
            let signature =
                fluxpay_infra::provider_callbacks::sign_callback(WEBHOOK_SECRET, timestamp, &body);
            let response = app
                .clone()
                .oneshot(
                    Request::post("/api/v1/provider-webhooks/psp-a")
                        .header(header::CONTENT_TYPE, "application/json")
                        .header("x-psp-event-id", &event_id)
                        .header("x-psp-timestamp", timestamp.to_string())
                        .header("x-psp-signature", format!("v1={signature}"))
                        .body(Body::from(body))
                        .unwrap(),
                )
                .await
                .unwrap();
            response.status()
        }
    };
    assert_eq!(
        send_signed(raw_payload.clone(), event_id.clone()).await,
        StatusCode::OK
    );
    let jobs_after: i64 = sqlx::query_scalar("SELECT count(*) FROM jobs")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(jobs_before, jobs_after);

    // Same event ID with a different payload is quarantined with a case and no overwrite.
    let mut conflicting: Value = serde_json::from_slice(&raw_payload).unwrap();
    conflicting["amount"] = json!(1);
    let conflicting_body = serde_json::to_vec(&conflicting).unwrap();
    assert_eq!(
        send_signed(conflicting_body, event_id.clone()).await,
        StatusCode::ACCEPTED
    );
    let conflict_counts: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM inbox_events),
                (SELECT count(*) FROM inbox_conflicts),
                (SELECT count(*) FROM reconciliation_cases WHERE case_type = 'PROVIDER_EVENT_CONFLICT')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(conflict_counts, (1, 1, 1));
    assert_eq!(provider_id, "psp-a");
    assert_eq!(payload_hash.len(), 32);

    // A late inquiry after the callback is a duplicate and cannot double-post the capture.
    sqlx::query("UPDATE provider_jobs SET available_at = now() WHERE operation_id = $1")
        .bind(&operation_id)
        .execute(&pool)
        .await
        .unwrap();
    let inquiry = jobs.claim().await.unwrap().unwrap();
    assert!(inquiry.inquiry);
    let receipt = provider_worker
        .dispatch(&provider_routing, &inquiry)
        .await
        .unwrap();
    assert!(jobs.finish(&inquiry, Some(receipt)).await.unwrap());
    let captures: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM journals WHERE posting_kind = 'CAPTURE'),
                (SELECT count(*) FROM capture_allocations),
                (SELECT count(*) FROM outbox_events WHERE event_type = 'payment.succeeded')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(captures, (1, 1, 1));

    // Outbox fan-out creates one delivery job; receiver fails twice then succeeds.
    worker.enqueue_outbox_jobs().await.unwrap();
    drain(&worker).await;
    {
        let receiver = receiver_state.lock().await;
        assert_eq!(receiver.requests.len(), 1);
        assert!(receiver.requests[0].signature_valid);
    }
    let delivery: (String, i32) = sqlx::query_as("SELECT status, attempts FROM webhook_deliveries")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(delivery, ("PENDING".into(), 1));
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT state FROM jobs WHERE kind = 'WEBHOOK_DELIVERY'")
            .fetch_one(&pool)
            .await
            .unwrap(),
        "RETRY_WAIT"
    );

    for expected_attempts in [2, 3] {
        sqlx::query(
            "UPDATE jobs SET available_at = now() WHERE kind = 'WEBHOOK_DELIVERY' AND state = 'RETRY_WAIT'",
        )
        .execute(&pool)
        .await
        .unwrap();
        drain(&worker).await;
        let attempts: i32 = sqlx::query_scalar("SELECT attempts FROM webhook_deliveries")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(attempts, expected_attempts);
    }
    let delivery_state: String = sqlx::query_scalar("SELECT status FROM webhook_deliveries")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(delivery_state, "SUCCEEDED");
    let attempt_rows: i64 = sqlx::query_scalar("SELECT count(*) FROM webhook_delivery_attempts")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(attempt_rows, 3);
    {
        let receiver = receiver_state.lock().await;
        assert_eq!(receiver.requests.len(), 3);
        assert!(
            receiver
                .requests
                .iter()
                .all(|request| request.signature_valid)
        );
        let event_id = receiver.requests[0].event_id.clone();
        assert!(receiver.requests.iter().all(
            |request| request.event_id == event_id && request.body == receiver.requests[0].body
        ));
    }

    let (status, deliveries) = api_request(
        &app,
        Method::GET,
        "/api/v1/webhook-deliveries",
        Some(&webhook_token),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let delivery_id = deliveries["data"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(deliveries["data"][0]["status"], "SUCCEEDED");
    assert_eq!(deliveries["data"][0]["attempts"], 3);
    let (status, detail) = api_request(
        &app,
        Method::GET,
        &format!("/api/v1/webhook-deliveries/{delivery_id}"),
        Some(&webhook_token),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail["data"]["attempts"].as_array().unwrap().len(), 3);

    // Manual replay keeps the logical event ID and records an audit entry.
    let (status, _) = api_request(
        &app,
        Method::POST,
        &format!("/api/v1/webhook-deliveries/{delivery_id}/replay"),
        Some(&webhook_token),
        None,
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    drain(&worker).await;
    {
        let receiver = receiver_state.lock().await;
        assert_eq!(receiver.requests.len(), 4);
        assert_eq!(receiver.requests[3].event_id, receiver.requests[0].event_id);
        assert!(receiver.requests[3].signature_valid);
    }
    let audit_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_events WHERE action = 'webhook_delivery.replayed' AND actor_type = 'MERCHANT'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(audit_count, 1);

    // Re-running fan-out does not duplicate deliveries.
    worker.enqueue_outbox_jobs().await.unwrap();
    drain(&worker).await;
    let delivery_count: i64 = sqlx::query_scalar("SELECT count(*) FROM webhook_deliveries")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(delivery_count, 1);

    api_server.abort();
    psp_server.abort();
    receiver_server.abort();
}
