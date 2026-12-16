use std::sync::Arc;

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Method, Request, StatusCode, header},
};
use fluxpay_api::{handlers::routes::build_routes, state::AppState};
use fluxpay_infra::{provider_routing::ProviderRouting, worker::InfraWorker};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const ORIGIN: &str = "http://localhost:5173";
const SERVICE: &str = "dashboard-test-provider-service-token";
const ENC: [u8; 32] = [4; 32];

fn routing() -> ProviderRouting {
    ProviderRouting::from_json(
        &json!({"version":1,"providers":[{
            "id":"psp-a","base_url":"http://127.0.0.1:9999","enabled":true,"priority":10,
            "token_env":"DASHBOARD_SERVICE_TOKEN_ENV",
            "capabilities":[{"method":"CARD_TEST","capture_mode":"AUTOMATIC"}]
        }]})
        .to_string(),
        |name| (name == "DASHBOARD_SERVICE_TOKEN_ENV").then(|| SERVICE.to_owned()),
    )
    .unwrap()
}

struct Response {
    status: StatusCode,
    headers: HeaderMap,
    body: Value,
}

async fn request(
    app: &Router,
    method: Method,
    path: &str,
    cookie: Option<&str>,
    bearer: Option<&str>,
    origin: Option<&str>,
    idempotency: Option<&str>,
    payload: Option<Value>,
) -> Response {
    let mut builder = Request::builder().method(method).uri(path);
    if let Some(cookie) = cookie {
        builder = builder.header(header::COOKIE, cookie);
    }
    if let Some(bearer) = bearer {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {bearer}"));
    }
    if let Some(origin) = origin {
        builder = builder.header(header::ORIGIN, origin);
    }
    if let Some(idempotency) = idempotency {
        builder = builder.header("Idempotency-Key", idempotency);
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
    let (parts, body) = response.into_parts();
    let body = to_bytes(body, 131_072).await.unwrap();
    let body = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body).unwrap_or(Value::Null)
    };
    Response {
        status: parts.status,
        headers: parts.headers,
        body,
    }
}

async fn create_account(app: &Router, email: &str) -> (String, String) {
    let credentials = json!({"email": email, "password": "sandbox-test-password"});
    let registered = request(
        app,
        Method::POST,
        "/api/v1/auth/register",
        None,
        None,
        Some(ORIGIN),
        None,
        Some(credentials.clone()),
    )
    .await;
    assert_eq!(registered.status, StatusCode::CREATED);
    let login = request(
        app,
        Method::POST,
        "/api/v1/auth/login",
        None,
        None,
        Some(ORIGIN),
        None,
        Some(credentials),
    )
    .await;
    assert_eq!(login.status, StatusCode::OK);
    let cookie = login.headers[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    (
        registered.body["data"]["id"].as_str().unwrap().to_owned(),
        cookie,
    )
}

async fn create_merchant(app: &Router, cookie: &str, email: &str) -> String {
    let response = request(
        app,
        Method::POST,
        "/api/v1/merchants",
        Some(cookie),
        None,
        Some(ORIGIN),
        None,
        Some(json!({"name": "Dashboard Shop", "email": email})),
    )
    .await;
    assert_eq!(response.status, StatusCode::CREATED);
    response.body["data"]["id"].as_str().unwrap().to_owned()
}

#[sqlx::test(migrations = "../../migrations")]
async fn dashboard_dual_auth_analytics_detail_routing_and_csrf(pool: PgPool) {
    let origins = vec![ORIGIN.parse().unwrap()];
    let state = Arc::new(AppState::new_with_config(
        &pool,
        "local",
        origins.clone(),
        "http://localhost:3000",
        ENC,
        routing(),
        0,
        vec!["http://127.0.0.1:9090".into()],
        None,
    ));
    let app = build_routes(origins).with_state(state.clone());

    let (_, owner) = create_account(&app, "owner-dash@example.test").await;
    let (viewer_id, viewer) = create_account(&app, "viewer-dash@example.test").await;
    let (_, outsider) = create_account(&app, "outsider-dash@example.test").await;
    let merchant_id = create_merchant(&app, &owner, "dash-shop@example.test").await;

    let added = request(
        &app,
        Method::POST,
        &format!("/api/v1/merchants/{merchant_id}/members"),
        Some(&owner),
        None,
        Some(ORIGIN),
        None,
        Some(json!({"email": "viewer-dash@example.test"})),
    )
    .await;
    assert_eq!(added.status, StatusCode::CREATED);
    let membership: String = sqlx::query_scalar(
        "SELECT role FROM merchant_memberships WHERE merchant_id = $1 AND user_id = $2",
    )
    .bind(&merchant_id)
    .bind(&viewer_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(membership, "viewer");

    // Seed one captured intent plus two cohort intents for analytics.
    sqlx::query(
        "INSERT INTO payment_intents
         (id, merchant_id, order_ref, amount, currency, capture_mode, status, version, expires_at)
         VALUES
         ('pay-owned', $1, 'dash-owned', 10000, 'IDR', 'AUTOMATIC', 'SUCCEEDED', 2, now() + interval '1 hour'),
         ('pay-processing', $1, 'dash-processing', 5000, 'IDR', 'AUTOMATIC', 'PROCESSING', 2, now() + interval '1 hour'),
         ('pay-canceled', $1, 'dash-canceled', 2000, 'IDR', 'AUTOMATIC', 'CANCELED', 2, now() + interval '1 hour')",
    )
    .bind(&merchant_id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO payment_attempts (id, payment_intent_id, status)
         VALUES ('attempt-owned', 'pay-owned', 'CAPTURED')",
    )
    .execute(&pool)
    .await
    .unwrap();
    let provider_ref = ulid::Ulid::generate().to_string();
    sqlx::query(
        "INSERT INTO provider_operations
         (id, attempt_id, provider_id, provider_origin, routing_version, routing_reason,
          request, status, provider_ref, provider_version)
         VALUES ('op-owned', 'attempt-owned', 'psp-a', 'http://127.0.0.1:9999', 1, 'fixture',
                 $1, 'SUCCEEDED', $2, 1)",
    )
    .bind(json!({
        "operation_id": "op-owned",
        "type": "CHARGE",
        "merchant_ref": merchant_id,
        "amount": 10000,
        "currency": "IDR",
        "method": "CARD_TEST"
    }))
    .bind(&provider_ref)
    .execute(&pool)
    .await
    .unwrap();
    let worker = InfraWorker::new(pool.clone(), Arc::new(routing()), Some(ENC));
    assert_eq!(worker.backfill_captures().await.unwrap(), 1);

    let list_path = format!("/api/v1/payments?merchant_id={merchant_id}");
    let detail_path = format!("/api/v1/payments/pay-owned?merchant_id={merchant_id}");

    // Session reads work without Origin; missing session/merchant context fails clearly.
    let listed = request(
        &app,
        Method::GET,
        &list_path,
        Some(&owner),
        None,
        None,
        None,
        None,
    )
    .await;
    assert_eq!(listed.status, StatusCode::OK);
    assert_eq!(listed.body["data"].as_array().unwrap().len(), 3);
    assert!(listed.body["data"][0].get("attempts").is_none());
    assert_eq!(
        request(&app, Method::GET, &list_path, None, None, None, None, None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    let missing_merchant = request(
        &app,
        Method::GET,
        "/api/v1/payments",
        Some(&owner),
        None,
        None,
        None,
        None,
    )
    .await;
    assert_eq!(missing_merchant.status, StatusCode::BAD_REQUEST);
    assert_eq!(missing_merchant.body["error"]["code"], "VALIDATION_ERROR");
    for cookie in [&owner, &viewer] {
        let detail = request(
            &app,
            Method::GET,
            &detail_path,
            Some(cookie),
            None,
            None,
            None,
            None,
        )
        .await;
        assert_eq!(detail.status, StatusCode::OK);
        assert_eq!(detail.body["data"]["attempts"].as_array().unwrap().len(), 1);
        assert_eq!(detail.body["data"]["attempts"][0]["status"], "CAPTURED");
        assert_eq!(detail.body["data"]["refund_totals"]["reserved"], 0);
        assert_eq!(detail.body["data"]["refundable_amount"], 10000);
        assert_eq!(
            detail.body["data"]["settlement_summary"]["settlement_state"],
            "PENDING"
        );
        assert_eq!(
            detail.body["data"]["settlement_summary"]["gross_amount"],
            10000
        );
    }
    assert_eq!(
        request(
            &app,
            Method::GET,
            &detail_path,
            Some(&outsider),
            None,
            None,
            None,
            None
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );

    // Viewer read-only access across all dashboard read routes.
    for path in [
        "/api/v1/balances".to_string(),
        "/api/v1/ledger".to_string(),
        "/api/v1/ledger/export".to_string(),
        "/api/v1/refunds".to_string(),
        "/api/v1/settlements".to_string(),
        "/api/v1/payouts".to_string(),
        "/api/v1/routing".to_string(),
        "/api/v1/analytics".to_string(),
    ] {
        let path = if path.contains('?') {
            path
        } else {
            format!("{path}?merchant_id={merchant_id}")
        };
        let response = request(
            &app,
            Method::GET,
            &path,
            Some(&viewer),
            None,
            None,
            None,
            None,
        )
        .await;
        assert_eq!(response.status, StatusCode::OK, "viewer GET {path}");
    }
    assert_eq!(
        request(
            &app,
            Method::GET,
            &format!("/api/v1/balances?merchant_id={merchant_id}"),
            Some(&outsider),
            None,
            None,
            None,
            None
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );

    // Routing view is sanitized.
    let routing_response = request(
        &app,
        Method::GET,
        &format!("/api/v1/routing?merchant_id={merchant_id}"),
        Some(&viewer),
        None,
        None,
        None,
        None,
    )
    .await;
    assert_eq!(routing_response.status, StatusCode::OK);
    let routing_data = &routing_response.body["data"];
    assert_eq!(routing_data["version"], 1);
    assert_eq!(
        routing_data["selection"],
        "lowest_priority_then_provider_id"
    );
    assert_eq!(routing_data["providers"][0]["id"], "psp-a");
    assert_eq!(routing_data["providers"][0]["priority"], 10);
    assert!(routing_data["providers"][0].get("base_url").is_none());
    assert!(routing_data["providers"][0].get("service_token").is_none());

    // Analytics denominator includes unresolved intents in the cohort.
    let analytics_path = format!(
        "/api/v1/analytics?merchant_id={merchant_id}&from=2020-01-01T00:00:00Z&before=2100-01-01T00:00:00Z"
    );
    let analytics = request(
        &app,
        Method::GET,
        &analytics_path,
        Some(&viewer),
        None,
        None,
        None,
        None,
    )
    .await;
    assert_eq!(analytics.status, StatusCode::OK);
    let totals = &analytics.body["data"]["totals"];
    assert_eq!(totals["intents"], 3);
    assert_eq!(totals["succeeded"], 1);
    assert_eq!(totals["unresolved"], 1);
    assert_eq!(totals["volume"], 17000);
    assert_eq!(totals["succeeded_volume"], 10000);
    assert_eq!(totals["success_rate"], 0.3333);
    assert!(analytics.body["data"]["as_of"].is_string());
    assert_eq!(analytics.body["data"]["bucket"], "day");
    assert!(
        !analytics.body["data"]["buckets"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    for bad in [
        format!("/api/v1/analytics?merchant_id={merchant_id}&bucket=hour"),
        format!(
            "/api/v1/analytics?merchant_id={merchant_id}&from=2030-01-01T00:00:00Z&before=2020-01-01T00:00:00Z"
        ),
        format!("/api/v1/analytics?merchant_id={merchant_id}&from=bad"),
    ] {
        let response = request(
            &app,
            Method::GET,
            &bad,
            Some(&owner),
            None,
            None,
            None,
            None,
        )
        .await;
        assert_eq!(response.status, StatusCode::BAD_REQUEST, "{bad}");
    }

    // Session writes require owner role and trusted Origin; viewer is rejected server-side.
    let refund_path = format!("/api/v1/payments/pay-owned/refunds?merchant_id={merchant_id}");
    let refund_body = Some(json!({"amount": 1000, "reason": "dashboard refund"}));
    for (cookie, origin, expected, code) in [
        (
            &viewer,
            Some(ORIGIN),
            StatusCode::FORBIDDEN,
            Some("OWNER_MEMBERSHIP_REQUIRED"),
        ),
        (
            &owner,
            None,
            StatusCode::FORBIDDEN,
            Some("CSRF_ORIGIN_DENIED"),
        ),
        (
            &owner,
            Some("http://evil.example.test"),
            StatusCode::FORBIDDEN,
            Some("CSRF_ORIGIN_DENIED"),
        ),
        (
            &outsider,
            Some(ORIGIN),
            StatusCode::NOT_FOUND,
            Some("NOT_FOUND"),
        ),
    ] {
        let response = request(
            &app,
            Method::POST,
            &refund_path,
            Some(cookie),
            None,
            origin,
            Some("refund-denied"),
            refund_body.clone(),
        )
        .await;
        assert_eq!(response.status, expected);
        if let Some(code) = code {
            assert_eq!(response.body["error"]["code"], code);
        }
    }
    let refund = request(
        &app,
        Method::POST,
        &refund_path,
        Some(&owner),
        None,
        Some(ORIGIN),
        Some("refund-dashboard-1"),
        refund_body,
    )
    .await;
    assert_eq!(refund.status, StatusCode::ACCEPTED);
    assert_eq!(refund.body["data"]["status"], "REQUESTED");

    let detail = request(
        &app,
        Method::GET,
        &detail_path,
        Some(&owner),
        None,
        None,
        None,
        None,
    )
    .await;
    assert_eq!(detail.body["data"]["refund_totals"]["reserved"], 1000);
    assert_eq!(detail.body["data"]["refundable_amount"], 9000);
    let balances = request(
        &app,
        Method::GET,
        &format!("/api/v1/balances?merchant_id={merchant_id}"),
        Some(&viewer),
        None,
        None,
        None,
        None,
    )
    .await;
    assert_eq!(balances.body["data"]["pending"], 9000);
    assert_eq!(balances.body["data"]["refund_reserved"], 1000);

    // Payout write uses the same owner/CSRF rules; insufficient funds is a business response after auth.
    let payout_path = format!("/api/v1/payouts?merchant_id={merchant_id}");
    let viewer_payout = request(
        &app,
        Method::POST,
        &payout_path,
        Some(&viewer),
        None,
        Some(ORIGIN),
        Some("payout-viewer"),
        Some(json!({"amount": 1})),
    )
    .await;
    assert_eq!(viewer_payout.status, StatusCode::FORBIDDEN);
    assert_eq!(
        viewer_payout.body["error"]["code"],
        "OWNER_MEMBERSHIP_REQUIRED"
    );
    let owner_payout = request(
        &app,
        Method::POST,
        &payout_path,
        Some(&owner),
        None,
        Some(ORIGIN),
        Some("payout-owner"),
        Some(json!({"amount": 1})),
    )
    .await;
    assert_eq!(owner_payout.status, StatusCode::CONFLICT);
    assert_eq!(owner_payout.body["error"]["code"], "INSUFFICIENT_BALANCE");

    // Webhook settings require owner session + CSRF; API key and session ownership stay tenant-scoped.
    let webhook_path = format!("/api/v1/webhook-endpoints?merchant_id={merchant_id}");
    assert_eq!(
        request(
            &app,
            Method::GET,
            &webhook_path,
            Some(&viewer),
            None,
            None,
            None,
            None
        )
        .await
        .status,
        StatusCode::FORBIDDEN
    );
    let webhook_body = Some(json!({
        "url": "http://127.0.0.1:9090/hook",
        "event_types": ["payment.succeeded"]
    }));
    let no_origin = request(
        &app,
        Method::POST,
        &webhook_path,
        Some(&owner),
        None,
        None,
        None,
        webhook_body.clone(),
    )
    .await;
    assert_eq!(no_origin.status, StatusCode::FORBIDDEN);
    assert_eq!(no_origin.body["error"]["code"], "CSRF_ORIGIN_DENIED");
    let created = request(
        &app,
        Method::POST,
        &webhook_path,
        Some(&owner),
        None,
        Some(ORIGIN),
        None,
        webhook_body,
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED);
    assert!(created.body["data"]["secret"].is_string());
    let endpoint_id = created.body["data"]["id"].as_str().unwrap().to_owned();
    let test_path =
        format!("/api/v1/webhook-endpoints/{endpoint_id}/test?merchant_id={merchant_id}");
    let no_origin_test = request(
        &app,
        Method::POST,
        &test_path,
        Some(&owner),
        None,
        None,
        None,
        None,
    )
    .await;
    assert_eq!(no_origin_test.status, StatusCode::FORBIDDEN);
    assert_eq!(no_origin_test.body["error"]["code"], "CSRF_ORIGIN_DENIED");
    let viewer_test = request(
        &app,
        Method::POST,
        &test_path,
        Some(&viewer),
        None,
        Some(ORIGIN),
        None,
        None,
    )
    .await;
    assert_eq!(viewer_test.status, StatusCode::FORBIDDEN);
    let queued_test = request(
        &app,
        Method::POST,
        &test_path,
        Some(&owner),
        None,
        Some(ORIGIN),
        None,
        None,
    )
    .await;
    assert_eq!(
        queued_test.status,
        StatusCode::ACCEPTED,
        "{}",
        queued_test.body
    );
    assert_eq!(queued_test.body["data"]["event_type"], "webhook.test");
    let delivery_id = queued_test.body["data"]["id"].as_str().unwrap().to_owned();
    let test_rows: (String, String) = sqlx::query_as(
        "SELECT d.event_type, j.kind
         FROM webhook_deliveries d JOIN jobs j ON j.logical_id = d.id
         WHERE d.id = $1",
    )
    .bind(&delivery_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        test_rows,
        ("webhook.test".into(), "WEBHOOK_DELIVERY".into())
    );
    let audit_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_events WHERE action = 'webhook.test_sent' AND resource_id = $1",
    )
    .bind(&endpoint_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(audit_count, 1);

    // Dashboard payment creation now supports owner session + merchant_id + Origin (post-M11).
    let session_create = request(
        &app,
        Method::POST,
        &format!("/api/v1/payments?merchant_id={merchant_id}"),
        Some(&owner),
        None,
        Some(ORIGIN),
        Some("session-create"),
        Some(json!({
            "order_ref": "session-created",
            "amount": 1000,
            "currency": "IDR",
            "capture_mode": "AUTOMATIC"
        })),
    )
    .await;
    assert_eq!(session_create.status, StatusCode::CREATED);
    assert_eq!(session_create.body["data"]["order_ref"], "session-created");

    // Bearer API key auth still works for reads and writes without merchant_id/Origin.
    let key = request(
        &app,
        Method::POST,
        &format!("/api/v1/api-keys?merchant_id={merchant_id}"),
        Some(&owner),
        None,
        Some(ORIGIN),
        None,
        Some(json!({"scopes": ["payments:read", "payments:write"]})),
    )
    .await;
    assert_eq!(key.status, StatusCode::CREATED);
    let token = key.body["data"]["token"].as_str().unwrap().to_owned();
    let bearer_list = request(
        &app,
        Method::GET,
        "/api/v1/payments",
        None,
        Some(&token),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(bearer_list.status, StatusCode::OK);
    let bearer_detail = request(
        &app,
        Method::GET,
        "/api/v1/payments/pay-owned",
        None,
        Some(&token),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(bearer_detail.status, StatusCode::OK);
    assert_eq!(
        bearer_detail.body["data"]["attempts"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let bearer_create = request(
        &app,
        Method::POST,
        "/api/v1/payments",
        None,
        Some(&token),
        None,
        Some("api-created-1"),
        Some(json!({
            "order_ref": "api-created",
            "amount": 1500,
            "currency": "IDR",
            "capture_mode": "AUTOMATIC"
        })),
    )
    .await;
    assert_eq!(bearer_create.status, StatusCode::CREATED);
    let bearer_analytics = request(
        &app,
        Method::GET,
        "/api/v1/analytics?from=2020-01-01T00:00:00Z&before=2100-01-01T00:00:00Z",
        None,
        Some(&token),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(bearer_analytics.status, StatusCode::OK);
    assert_eq!(bearer_analytics.body["data"]["totals"]["intents"], 5);
}

#[sqlx::test(migrations = "../../migrations")]
async fn dashboard_owner_creates_payment_with_session_csrf_and_idempotency(pool: PgPool) {
    let origins = vec![ORIGIN.parse().unwrap()];
    let state = Arc::new(AppState::new_with_config(
        &pool,
        "local",
        origins.clone(),
        "http://localhost:5173",
        ENC,
        routing(),
        0,
        vec!["http://127.0.0.1:9090".into()],
        None,
    ));
    let app = build_routes(origins).with_state(state.clone());

    let (owner_id, owner) = create_account(&app, "owner-create@example.test").await;
    let (viewer_id, viewer) = create_account(&app, "viewer-create@example.test").await;
    let (_, outsider) = create_account(&app, "outsider-create@example.test").await;
    let merchant_id = create_merchant(&app, &owner, "create-shop@example.test").await;
    let added = request(
        &app,
        Method::POST,
        &format!("/api/v1/merchants/{merchant_id}/members"),
        Some(&owner),
        None,
        Some(ORIGIN),
        None,
        Some(json!({"email": "viewer-create@example.test"})),
    )
    .await;
    assert_eq!(added.status, StatusCode::CREATED);

    let payload = json!({
        "order_ref": " dash-order-1 ",
        "amount": 125000,
        "currency": "IDR",
        "capture_mode": "AUTOMATIC",
        "description": "Created from dashboard"
    });
    let create_path = format!("/api/v1/payments?merchant_id={merchant_id}");

    let missing_origin = request(
        &app,
        Method::POST,
        &create_path,
        Some(&owner),
        None,
        None,
        Some("dash-create-1"),
        Some(payload.clone()),
    )
    .await;
    assert_eq!(missing_origin.status, StatusCode::FORBIDDEN);
    assert_eq!(missing_origin.body["error"]["code"], "CSRF_ORIGIN_DENIED");

    let missing_merchant = request(
        &app,
        Method::POST,
        "/api/v1/payments",
        Some(&owner),
        None,
        Some(ORIGIN),
        Some("dash-create-1"),
        Some(payload.clone()),
    )
    .await;
    assert_eq!(missing_merchant.status, StatusCode::BAD_REQUEST);
    assert_eq!(missing_merchant.body["error"]["code"], "VALIDATION_ERROR");

    let viewer_attempt = request(
        &app,
        Method::POST,
        &create_path,
        Some(&viewer),
        None,
        Some(ORIGIN),
        Some("dash-create-viewer"),
        Some(payload.clone()),
    )
    .await;
    assert_eq!(viewer_attempt.status, StatusCode::FORBIDDEN);
    assert_eq!(
        viewer_attempt.body["error"]["code"],
        "OWNER_MEMBERSHIP_REQUIRED"
    );

    let outsider_attempt = request(
        &app,
        Method::POST,
        &create_path,
        Some(&outsider),
        None,
        Some(ORIGIN),
        Some("dash-create-outsider"),
        Some(payload.clone()),
    )
    .await;
    assert_eq!(outsider_attempt.status, StatusCode::NOT_FOUND);

    let created = request(
        &app,
        Method::POST,
        &create_path,
        Some(&owner),
        None,
        Some(ORIGIN),
        Some("dash-create-1"),
        Some(payload.clone()),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    let payment_id = created.body["data"]["id"].as_str().unwrap().to_owned();
    assert_eq!(created.body["data"]["order_ref"], "dash-order-1");
    assert_eq!(created.body["data"]["status"], "REQUIRES_PAYMENT");
    assert!(
        created.body["data"]["checkout_url"]
            .as_str()
            .unwrap()
            .ends_with(&format!("/checkout/{}", payment_id).replace(&payment_id, ""))
            || created.body["data"]["checkout_url"]
                .as_str()
                .unwrap()
                .contains("/checkout/")
    );
    assert_eq!(
        created.headers[header::CACHE_CONTROL].to_str().unwrap(),
        "no-store"
    );
    let stored_merchant: String =
        sqlx::query_scalar("SELECT merchant_id FROM payment_intents WHERE id = $1")
            .bind(&payment_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(stored_merchant, merchant_id);

    let replayed = request(
        &app,
        Method::POST,
        &create_path,
        Some(&owner),
        None,
        Some(ORIGIN),
        Some("dash-create-1"),
        Some(payload.clone()),
    )
    .await;
    assert_eq!(replayed.status, StatusCode::CREATED);
    assert_eq!(replayed.body["data"]["id"], payment_id.as_str());
    assert_eq!(
        replayed.body["data"]["checkout_url"],
        created.body["data"]["checkout_url"]
    );

    let mut changed = payload.clone();
    changed["amount"] = json!(126000);
    let conflict = request(
        &app,
        Method::POST,
        &create_path,
        Some(&owner),
        None,
        Some(ORIGIN),
        Some("dash-create-1"),
        Some(changed),
    )
    .await;
    assert_eq!(conflict.status, StatusCode::CONFLICT);
    assert_eq!(conflict.body["error"]["code"], "IDEMPOTENCY_CONFLICT");

    let duplicate_order = request(
        &app,
        Method::POST,
        &create_path,
        Some(&owner),
        None,
        Some(ORIGIN),
        Some("dash-create-2"),
        Some(payload),
    )
    .await;
    assert_eq!(duplicate_order.status, StatusCode::CONFLICT);
    assert_eq!(
        duplicate_order.body["error"]["code"],
        "ORDER_ALREADY_EXISTS"
    );

    // Bearer API key remains supported without a browser Origin.
    let merchant_id = merchant_id.clone();
    let (_, bearer) = state
        .api_key_uc
        .create(&merchant_id, &owner_id, vec!["payments:write".into()])
        .await
        .unwrap();
    let bearer_created = request(
        &app,
        Method::POST,
        "/api/v1/payments",
        None,
        Some(&bearer),
        None,
        Some("dash-create-bearer"),
        Some(json!({
            "order_ref": "bearer-order-1",
            "amount": 50000,
            "currency": "IDR",
            "capture_mode": "MANUAL"
        })),
    )
    .await;
    assert_eq!(bearer_created.status, StatusCode::CREATED);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM payment_intents")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 2);
    let _ = viewer_id;
}

#[sqlx::test(migrations = "../../migrations")]
async fn dashboard_owner_capture_and_cancel_with_session_csrf(pool: PgPool) {
    let origins = vec![ORIGIN.parse().unwrap()];
    let state = Arc::new(AppState::new_with_config(
        &pool,
        "local",
        origins.clone(),
        "http://localhost:5173",
        ENC,
        routing(),
        0,
        vec![],
        None,
    ));
    let app = build_routes(origins).with_state(state);

    let (_, owner) = create_account(&app, "owner-action@example.test").await;
    let (_, viewer) = create_account(&app, "viewer-action@example.test").await;
    let (_, outsider) = create_account(&app, "outsider-action@example.test").await;
    let merchant_id = create_merchant(&app, &owner, "action-shop@example.test").await;
    assert_eq!(
        request(
            &app,
            Method::POST,
            &format!("/api/v1/merchants/{merchant_id}/members"),
            Some(&owner),
            None,
            Some(ORIGIN),
            None,
            Some(json!({"email": "viewer-action@example.test"})),
        )
        .await
        .status,
        StatusCode::CREATED
    );

    for (intent_id, provider_ref) in [("sess-cap", "auth-cap"), ("sess-cancel", "auth-cancel")] {
        let attempt_id = format!("{intent_id}-attempt");
        let op_id = format!("{intent_id}-auth");
        sqlx::query(
            "INSERT INTO payment_intents
             (id, merchant_id, order_ref, amount, currency, capture_mode, status, version, expires_at)
             VALUES ($1, $2, $1, 25000, 'IDR', 'MANUAL', 'AUTHORIZED', 2, now() + interval '1 hour')",
        )
        .bind(intent_id)
        .bind(&merchant_id)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO payment_attempts (id, payment_intent_id, status)
             VALUES ($1, $2, 'AUTHORIZED')",
        )
        .bind(&attempt_id)
        .bind(intent_id)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO provider_operations
             (id, attempt_id, provider_id, provider_origin, routing_version, routing_reason, request,
              status, provider_ref, provider_version)
             VALUES ($1, $2, 'psp-a', 'http://127.0.0.1:9999', 1, 'seeded',
                     jsonb_build_object('operation_id', $1::text, 'type', 'AUTHORIZE',
                       'merchant_ref', $3, 'amount', 25000, 'currency', 'IDR', 'method', 'CARD_TEST'),
                     'SUCCEEDED', $4, 1)",
        )
        .bind(&op_id)
        .bind(&attempt_id)
        .bind(&merchant_id)
        .bind(provider_ref)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO provider_jobs (operation_id, state) VALUES ($1, 'DONE')")
            .bind(&op_id)
            .execute(&pool)
            .await
            .unwrap();
    }

    let capture_path = format!("/api/v1/payments/sess-cap/capture?merchant_id={merchant_id}");
    let no_origin = request(
        &app,
        Method::POST,
        &capture_path,
        Some(&owner),
        None,
        None,
        None,
        None,
    )
    .await;
    assert_eq!(no_origin.status, StatusCode::FORBIDDEN);
    assert_eq!(no_origin.body["error"]["code"], "CSRF_ORIGIN_DENIED");
    let viewer_attempt = request(
        &app,
        Method::POST,
        &capture_path,
        Some(&viewer),
        None,
        Some(ORIGIN),
        None,
        None,
    )
    .await;
    assert_eq!(viewer_attempt.status, StatusCode::FORBIDDEN);
    assert_eq!(
        viewer_attempt.body["error"]["code"],
        "OWNER_MEMBERSHIP_REQUIRED"
    );
    assert_eq!(
        request(
            &app,
            Method::POST,
            &capture_path,
            Some(&outsider),
            None,
            Some(ORIGIN),
            None,
            None,
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    let captured = request(
        &app,
        Method::POST,
        &capture_path,
        Some(&owner),
        None,
        Some(ORIGIN),
        None,
        None,
    )
    .await;
    assert_eq!(captured.status, StatusCode::ACCEPTED, "{}", captured.body);
    assert!(captured.body["data"]["operation_id"].is_string());
    let cap_kind: String = sqlx::query_scalar(
        "SELECT request->>'type' FROM provider_operations
         WHERE attempt_id = 'sess-cap-attempt' AND request->>'type' = 'CAPTURE'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(cap_kind, "CAPTURE");

    let cancel_path = format!("/api/v1/payments/sess-cancel/cancel?merchant_id={merchant_id}");
    let cancelled = request(
        &app,
        Method::POST,
        &cancel_path,
        Some(&owner),
        None,
        Some(ORIGIN),
        None,
        None,
    )
    .await;
    assert_eq!(cancelled.status, StatusCode::ACCEPTED, "{}", cancelled.body);
    assert!(cancelled.body["data"]["operation_id"].is_string());
    let void_kind: String = sqlx::query_scalar(
        "SELECT request->>'type' FROM provider_operations
         WHERE attempt_id = 'sess-cancel-attempt' AND request->>'type' = 'VOID'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(void_kind, "VOID");
}
