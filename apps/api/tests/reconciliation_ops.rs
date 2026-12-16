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
use sha2::{Digest, Sha256};
use sqlx::{PgPool, postgres::PgPoolOptions};
use tokio::net::TcpListener;
use tower::ServiceExt;

const SERVICE: &str = "reconcile-test-provider-service-token";
const OPERATOR: &str = "reconcile-test-provider-operator-token";
const ENC: [u8; 32] = [11; 32];

fn routing(origin: &str) -> ProviderRouting {
    ProviderRouting::from_json(
        &json!({"version":1,"providers":[{
            "id":"psp-a","base_url":origin,"enabled":true,"priority":1,
            "token_env":"RECONCILE_SERVICE_TOKEN_ENV",
            "operator_token_env":"RECONCILE_OPERATOR_TOKEN_ENV",
            "capabilities":[{"method":"CARD_TEST","capture_mode":"AUTOMATIC"}]
        }]})
        .to_string(),
        |name| match name {
            "RECONCILE_SERVICE_TOKEN_ENV" => Some(SERVICE.into()),
            "RECONCILE_OPERATOR_TOKEN_ENV" => Some(OPERATOR.into()),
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

async fn psp_post_operator(psp: &Router, path: &str, payload: Value) -> StatusCode {
    psp.clone()
        .oneshot(
            Request::post(path)
                .header(header::AUTHORIZATION, format!("Bearer {OPERATOR}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap()
        .status()
}

#[sqlx::test(migrations = "../../migrations")]
async fn reconciliation_inquiry_and_operator_workflows(pool: PgPool) {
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
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let psp_router = psp.clone();
    let server = tokio::spawn(async move { axum::serve(listener, psp_router).await.unwrap() });

    let operator_hash: [u8; 32] = Sha256::digest(OPERATOR.as_bytes()).into();
    let state = Arc::new(AppState::new_with_config(
        &pool,
        "test",
        Vec::new(),
        "http://127.0.0.1:8080",
        ENC,
        routing(&origin),
        0,
        Vec::new(),
        Some(operator_hash),
    ));
    let app = build_routes(Vec::new()).with_state(state.clone());
    let (_, token) = state
        .api_key_uc
        .create(
            "merchant",
            "owner",
            vec![
                "payments:write".into(),
                "payments:read".into(),
                "balances:read".into(),
                "refunds:read".into(),
                "refunds:write".into(),
            ],
        )
        .await
        .unwrap();
    let provider_routing = routing(&origin);
    let jobs = PgProviderJobs::new(pool.clone());
    let provider_worker = ProviderWorker::new().unwrap();
    let infra = InfraWorker::new(pool.clone(), Arc::new(routing(&origin)), Some(ENC));

    // Operator routes require the separate operator credential.
    assert_eq!(
        api_request(&app, Method::GET, "/api/v1/ops/providers", None, None, None)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        api_request(
            &app,
            Method::GET,
            "/api/v1/ops/providers",
            Some("not-the-operator"),
            None,
            None,
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    let (status, providers) = api_request(
        &app,
        Method::GET,
        "/api/v1/ops/providers",
        Some(OPERATOR),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(providers["data"]["providers"][0]["id"], "psp-a");
    assert!(
        providers["data"]["providers"][0]
            .get("service_token")
            .is_none()
    );
    assert!(
        providers["data"]["providers"][0]
            .get("webhook_secret")
            .is_none()
    );
    assert_eq!(
        api_request(
            &app,
            Method::GET,
            "/api/v1/ops/jobs",
            Some(OPERATOR),
            None,
            None
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        api_request(
            &app,
            Method::GET,
            "/api/v1/ops/reconciliation",
            Some(OPERATOR),
            None,
            None
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        api_request(
            &app,
            Method::GET,
            "/api/v1/ops/audit",
            Some(OPERATOR),
            None,
            None
        )
        .await
        .0,
        StatusCode::OK
    );

    // Operator fault proxy reaches the provider with the separate provider operator token.
    let (status, fault) = api_request(
        &app,
        Method::POST,
        "/api/v1/ops/providers/psp-a/faults",
        Some(OPERATOR),
        None,
        Some(json!({"scenario":"OUTAGE","operation_id":"fault-op","count":1})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(fault["data"]["scenario"], "OUTAGE");
    let fault_rows: i64 =
        sqlx::query_scalar("SELECT count(*) FROM faults WHERE operation_id = 'fault-op'")
            .fetch_one(&psp_pool)
            .await
            .unwrap();
    assert_eq!(fault_rows, 1);
    assert_eq!(
        api_request(
            &app,
            Method::POST,
            "/api/v1/ops/providers/missing/faults",
            Some(OPERATOR),
            None,
            Some(json!({"scenario":"OUTAGE"})),
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );

    // A lost provider response is recovered by the periodic status inquiry scan.
    let (status, created) = api_request(
        &app,
        Method::POST,
        "/api/v1/payments",
        Some(&token),
        Some("reconcile-payment"),
        Some(json!({
            "order_ref":"reconcile-order",
            "amount":150000,
            "currency":"IDR",
            "capture_mode":"AUTOMATIC"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let payment_id = created["data"]["id"].as_str().unwrap().to_owned();
    let operation_id = jobs
        .enqueue_payment(&provider_routing, "merchant", &payment_id)
        .await
        .unwrap();
    assert_eq!(
        psp_post_operator(
            &psp,
            "/admin/faults",
            json!({"scenario":"LOST_RESPONSE","operation_id":operation_id}),
        )
        .await,
        StatusCode::CREATED
    );
    let job = jobs.claim().await.unwrap().unwrap();
    assert!(
        provider_worker
            .dispatch(&provider_routing, &job)
            .await
            .is_none()
    );
    assert!(jobs.finish(&job, None).await.unwrap());
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT status FROM payment_intents WHERE id = $1")
            .bind(&payment_id)
            .fetch_one(&pool)
            .await
            .unwrap(),
        "PROCESSING"
    );

    sqlx::query("UPDATE provider_operations SET next_check_at = now() WHERE id = $1")
        .bind(&operation_id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(infra.reconcile_status().await.unwrap(), 1);
    let (payment_status, capture_journals, succeeded_events): (String, i64, i64) = sqlx::query_as(
        "SELECT intent.status,
                (SELECT count(*) FROM journals WHERE source_type = 'PAYMENT_ATTEMPT' AND posting_kind = 'CAPTURE'),
                (SELECT count(*) FROM outbox_events WHERE aggregate_id = $1 AND event_type = 'payment.succeeded')
         FROM payment_intents intent WHERE intent.id = $1",
    )
    .bind(&payment_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(payment_status, "SUCCEEDED");
    assert_eq!(capture_journals, 1);
    assert_eq!(succeeded_events, 1);
    assert_eq!(
        sqlx::query_scalar::<_, String>(
            "SELECT status FROM payment_attempts WHERE payment_intent_id = $1"
        )
        .bind(&payment_id)
        .fetch_one(&pool)
        .await
        .unwrap(),
        "CAPTURED"
    );

    // Financial reconciliation finds an orphan provider record and a local mismatch once.
    let orphan_ref = ulid::Ulid::generate().to_string();
    let fingerprint = vec![7u8; 32];
    sqlx::query(
        "INSERT INTO operations
         (operation_id, merchant_ref, amount, provider_ref, request_fingerprint, kind, method, status)
         VALUES ('orphan-op', 'merchant', 12345, $1, $2, 'CHARGE', 'CARD_TEST', 'SUCCEEDED')",
    )
    .bind(&orphan_ref)
    .bind(&fingerprint)
    .execute(&psp_pool)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE provider_operations SET request = jsonb_set(request, '{amount}', '150001') WHERE id = $1",
    )
    .bind(&operation_id)
    .execute(&pool)
    .await
    .unwrap();
    infra.reconcile_reports().await.unwrap();
    let cases: Vec<(String, String)> =
        sqlx::query_as("SELECT case_type, case_key FROM reconciliation_cases ORDER BY case_type")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert!(
        cases
            .iter()
            .any(|(case_type, _)| case_type == "PROVIDER_RECORD_MISSING_LOCALLY")
    );
    assert!(
        cases
            .iter()
            .any(|(case_type, _)| case_type == "PROVIDER_REPORT_MISMATCH")
    );
    let count_before = cases.len() as i64;
    infra.reconcile_reports().await.unwrap();
    let count_after: i64 = sqlx::query_scalar("SELECT count(*) FROM reconciliation_cases")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count_before, count_after);

    // Balance projection drift is detected without mutating financial truth.
    let account_id: String = sqlx::query_scalar(
        "SELECT id FROM ledger_accounts
         WHERE owner_type = 'MERCHANT' AND owner_id = 'merchant' AND account_type = 'MERCHANT_PENDING'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query("UPDATE balance_projection SET balance = balance + 100 WHERE account_id = $1")
        .bind(&account_id)
        .execute(&pool)
        .await
        .unwrap();
    infra.reconcile_reports().await.unwrap();
    let drift_case: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM reconciliation_cases WHERE case_type = 'LEDGER_PROJECTION_MISMATCH'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(drift_case, 1);
    sqlx::query("UPDATE balance_projection SET balance = balance - 100 WHERE account_id = $1")
        .bind(&account_id)
        .execute(&pool)
        .await
        .unwrap();

    // Operator recheck records fresh provider evidence; resolve records reason and audit, never money state.
    let mismatch_case_id: String = sqlx::query_scalar(
        "SELECT id FROM reconciliation_cases WHERE case_type = 'PROVIDER_REPORT_MISMATCH' LIMIT 1",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let balance_before: i64 =
        sqlx::query_scalar("SELECT balance FROM balance_projection WHERE account_id = $1")
            .bind(&account_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let (status, rechecked) = api_request(
        &app,
        Method::POST,
        &format!("/api/v1/ops/reconciliation/{mismatch_case_id}/recheck"),
        Some(OPERATOR),
        None,
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rechecked["data"]["status"], "INVESTIGATING");
    assert!(rechecked["data"]["evidence"]["provider_check"].is_object());
    assert_eq!(
        api_request(
            &app,
            Method::POST,
            &format!("/api/v1/ops/reconciliation/{mismatch_case_id}/resolve"),
            Some(OPERATOR),
            None,
            Some(json!({"reason":"   "})),
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let (status, resolved) = api_request(
        &app,
        Method::POST,
        &format!("/api/v1/ops/reconciliation/{mismatch_case_id}/resolve"),
        Some(OPERATOR),
        None,
        Some(json!({"reason":"confirmed with provider evidence"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(resolved["data"]["status"], "RESOLVED");
    assert_eq!(
        resolved["data"]["resolution_reason"],
        "confirmed with provider evidence"
    );
    assert_eq!(resolved["data"]["resolved_by"], "operator");
    let balance_after: i64 =
        sqlx::query_scalar("SELECT balance FROM balance_projection WHERE account_id = $1")
            .bind(&account_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(balance_before, balance_after);
    let audit: Vec<String> =
        sqlx::query_scalar("SELECT action FROM audit_events ORDER BY created_at, id")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert!(audit.contains(&"provider.fault_configured".to_owned()));
    assert!(audit.contains(&"reconciliation.rechecked".to_owned()));
    assert!(audit.contains(&"reconciliation.resolved".to_owned()));

    // Safe job replay preserves logical IDs and does not duplicate financial postings.
    assert_eq!(
        api_request(
            &app,
            Method::POST,
            &format!("/api/v1/ops/jobs/{operation_id}/replay"),
            Some(OPERATOR),
            None,
            Some(json!({})),
        )
        .await
        .0,
        StatusCode::ACCEPTED
    );
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT state FROM provider_jobs WHERE operation_id = $1")
            .bind(&operation_id)
            .fetch_one(&pool)
            .await
            .unwrap(),
        "READY"
    );
    let replay_job = jobs.claim().await.unwrap().unwrap();
    let receipt = provider_worker
        .dispatch(&provider_routing, &replay_job)
        .await
        .unwrap();
    assert!(jobs.finish(&replay_job, Some(receipt)).await.unwrap());
    let capture_journals: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM journals WHERE source_type = 'PAYMENT_ATTEMPT' AND posting_kind = 'CAPTURE'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(capture_journals, 1);

    infra.enqueue_outbox_jobs().await.unwrap();
    let durable_job_id: String =
        sqlx::query_scalar("SELECT id FROM jobs WHERE kind = 'OUTBOX_FANOUT' LIMIT 1")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        api_request(
            &app,
            Method::POST,
            &format!("/api/v1/ops/jobs/{durable_job_id}/replay"),
            Some(OPERATOR),
            None,
            Some(json!({})),
        )
        .await
        .0,
        StatusCode::ACCEPTED
    );
    assert_eq!(
        api_request(
            &app,
            Method::POST,
            "/api/v1/ops/jobs/missing-job/replay",
            Some(OPERATOR),
            None,
            Some(json!({})),
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let audit: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_events WHERE action IN ('provider_job.replayed', 'job.replayed')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(audit, 2);

    server.abort();
}
