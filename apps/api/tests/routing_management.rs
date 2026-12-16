use std::sync::Arc;

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Method, Request, StatusCode, header},
};
use fluxpay_api::{handlers::routes::build_routes, state::AppState};
use fluxpay_infra::provider_routing::ProviderRouting;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const ORIGIN: &str = "http://localhost:5173";
const ENC: [u8; 32] = [5; 32];

fn routing() -> ProviderRouting {
    ProviderRouting::from_json(
        &json!({"version":1,"providers":[
            {"id":"psp-a","base_url":"http://127.0.0.1:9998","enabled":true,"priority":10,
             "token_env":"TEST_TOKEN","capabilities":[
                {"method":"CARD_TEST","capture_mode":"AUTOMATIC"},
                {"method":"CARD_TEST","capture_mode":"MANUAL"}
             ]},
            {"id":"psp-b","base_url":"http://127.0.0.1:9999","enabled":true,"priority":20,
             "token_env":"TEST_TOKEN","capabilities":[
                {"method":"CARD_TEST","capture_mode":"AUTOMATIC"},
                {"method":"CARD_TEST","capture_mode":"MANUAL"}
             ]}
        ]})
        .to_string(),
        |_| Some("routing-test-provider-service-token-0123456789".into()),
    )
    .unwrap()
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
) -> (StatusCode, HeaderMap, Value) {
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
    (parts.status, parts.headers, body)
}

async fn account_and_merchant(
    app: &Router,
    email: &str,
    merchant_email: &str,
) -> (String, String, String) {
    let credentials = json!({"email": email, "password": "sandbox-test-password"});
    let (status, _, registered) = request(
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
    assert_eq!(status, StatusCode::CREATED);
    let user_id = registered["data"]["id"].as_str().unwrap().to_owned();
    let (status, headers, _) = request(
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
    assert_eq!(status, StatusCode::OK);
    let cookie = headers[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    let (status, _, merchant) = request(
        app,
        Method::POST,
        "/api/v1/merchants",
        Some(&cookie),
        None,
        Some(ORIGIN),
        None,
        Some(json!({"name":"Routing Shop","email":merchant_email})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    (
        user_id,
        cookie,
        merchant["data"]["id"].as_str().unwrap().to_owned(),
    )
}

#[sqlx::test(migrations = "../../migrations")]
async fn owner_manages_merchant_routing_with_versions_audit_and_selection(pool: PgPool) {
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
    let app = build_routes(origins).with_state(state.clone());

    let (owner_id, owner, merchant_id) = account_and_merchant(
        &app,
        "routing-owner@example.test",
        "routing-shop@example.test",
    )
    .await;
    let (viewer_id, viewer, _) = account_and_merchant(
        &app,
        "routing-viewer@example.test",
        "other-routing-shop@example.test",
    )
    .await;
    let (_, outsider, _) = account_and_merchant(
        &app,
        "routing-outsider@example.test",
        "third-routing-shop@example.test",
    )
    .await;
    let added = request(
        &app,
        Method::POST,
        &format!("/api/v1/merchants/{merchant_id}/members"),
        Some(&owner),
        None,
        Some(ORIGIN),
        None,
        Some(json!({"email": "routing-viewer@example.test"})),
    )
    .await;
    assert_eq!(added.0, StatusCode::CREATED);
    let _ = viewer_id;

    let path = format!("/api/v1/routing?merchant_id={merchant_id}");
    let (status, _, initial) = request(
        &app,
        Method::GET,
        &path,
        Some(&owner),
        None,
        None,
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{initial}");
    assert_eq!(initial["data"]["version"], 1);
    assert_eq!(initial["data"]["source"], "environment");
    assert_eq!(initial["data"]["providers"][0]["id"], "psp-a");
    assert_eq!(initial["data"]["providers"][1]["id"], "psp-b");
    assert!(initial["data"]["providers"][0].get("base_url").is_none());
    assert!(
        initial["data"]["providers"][0]
            .get("service_token")
            .is_none()
    );

    let update_body = json!({
        "version": 1,
        "rules": [
            {"provider_id": "psp-a", "enabled": false, "priority": 10},
            {"provider_id": "psp-b", "enabled": true, "priority": 5}
        ]
    });
    let (status, _, _) = request(
        &app,
        Method::PUT,
        &path,
        Some(&owner),
        None,
        None,
        None,
        Some(update_body.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _, viewer_attempt) = request(
        &app,
        Method::PUT,
        &path,
        Some(&viewer),
        None,
        Some(ORIGIN),
        None,
        Some(update_body.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{viewer_attempt}");
    assert_eq!(viewer_attempt["error"]["code"], "OWNER_MEMBERSHIP_REQUIRED");
    let (status, _, _) = request(
        &app,
        Method::PUT,
        &path,
        Some(&outsider),
        None,
        Some(ORIGIN),
        None,
        Some(update_body.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    for (body, expected_status, expected_code) in [
        (
            json!({"version": 1, "rules": [{"provider_id": "psp-a", "enabled": true, "priority": 10}]}),
            StatusCode::BAD_REQUEST,
            "INVALID_ROUTING",
        ),
        (
            json!({"version": 1, "rules": [
                {"provider_id": "psp-a", "enabled": true, "priority": 10},
                {"provider_id": "psp-a", "enabled": true, "priority": 20}
            ]}),
            StatusCode::BAD_REQUEST,
            "INVALID_ROUTING",
        ),
        (
            json!({"version": 1, "rules": [
                {"provider_id": "psp-a", "enabled": false, "priority": 10},
                {"provider_id": "psp-b", "enabled": false, "priority": 20}
            ]}),
            StatusCode::BAD_REQUEST,
            "INVALID_ROUTING",
        ),
        (
            json!({"version": 99, "rules": [
                {"provider_id": "psp-a", "enabled": true, "priority": 10},
                {"provider_id": "psp-b", "enabled": true, "priority": 20}
            ]}),
            StatusCode::CONFLICT,
            "ROUTING_VERSION_CONFLICT",
        ),
    ] {
        let (status, _, body_out) = request(
            &app,
            Method::PUT,
            &path,
            Some(&owner),
            None,
            Some(ORIGIN),
            None,
            Some(body),
        )
        .await;
        assert_eq!(status, expected_status, "{body_out}");
        assert_eq!(body_out["error"]["code"], expected_code);
    }

    let (status, _, updated) = request(
        &app,
        Method::PUT,
        &path,
        Some(&owner),
        None,
        Some(ORIGIN),
        None,
        Some(update_body),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(updated["data"]["version"], 2);
    assert_eq!(updated["data"]["source"], "merchant");
    assert_eq!(updated["data"]["providers"][0]["id"], "psp-b");
    assert_eq!(updated["data"]["providers"][0]["priority"], 5);
    assert_eq!(updated["data"]["providers"][0]["overridden"], true);
    assert_eq!(updated["data"]["providers"][1]["id"], "psp-a");
    assert_eq!(updated["data"]["providers"][1]["enabled"], false);

    let rule_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM merchant_routing_rules WHERE merchant_id = $1")
            .bind(&merchant_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(rule_count, 2);
    let audit_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_events WHERE action = 'routing.updated' AND resource_id = $1 AND actor_id = $2",
    )
    .bind(&merchant_id)
    .bind(&owner_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(audit_count, 1);

    let (status, _, replayed_old_version) = request(
        &app,
        Method::PUT,
        &path,
        Some(&owner),
        None,
        Some(ORIGIN),
        None,
        Some(json!({"version": 1, "rules": [
            {"provider_id": "psp-a", "enabled": true, "priority": 10},
            {"provider_id": "psp-b", "enabled": true, "priority": 20}
        ]})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        replayed_old_version["error"]["code"],
        "ROUTING_VERSION_CONFLICT"
    );

    // Prefer psp-b (priority 1) over psp-a (priority 2); both remain enabled.
    let (status, _, preferred) = request(
        &app,
        Method::PUT,
        &path,
        Some(&owner),
        None,
        Some(ORIGIN),
        None,
        Some(json!({"version": 2, "rules": [
            {"provider_id": "psp-a", "enabled": true, "priority": 2},
            {"provider_id": "psp-b", "enabled": true, "priority": 1}
        ]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preferred}");
    assert_eq!(preferred["data"]["version"], 3);

    let (_, key_token) = state
        .api_key_uc
        .create(&merchant_id, &owner_id, vec!["payments:write".into()])
        .await
        .unwrap();
    let (status, _, created) = request(
        &app,
        Method::POST,
        "/api/v1/payments",
        None,
        Some(&key_token),
        None,
        Some("routing-create-1"),
        Some(json!({
            "order_ref": "routing-order-1",
            "amount": 150000,
            "currency": "IDR",
            "capture_mode": "AUTOMATIC"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let intent_id = created["data"]["id"].as_str().unwrap().to_owned();
    let checkout_token = created["data"]["checkout_url"]
        .as_str()
        .unwrap()
        .rsplit('/')
        .next()
        .unwrap()
        .to_owned();
    let (status, _, context) = request(
        &app,
        Method::GET,
        &format!("/api/v1/checkout/{checkout_token}"),
        None,
        None,
        None,
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        context["methods"]
            .as_array()
            .unwrap()
            .iter()
            .any(|method| method == "CARD_TEST")
    );
    let (status, _, confirmed) = request(
        &app,
        Method::POST,
        &format!("/api/v1/checkout/{checkout_token}/confirm"),
        None,
        None,
        None,
        None,
        Some(json!({"method": "CARD_TEST"})),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{confirmed}");
    let (provider_id, routing_version, reason): (String, i64, String) = sqlx::query_as(
        "SELECT op.provider_id, op.routing_version, op.routing_reason
         FROM provider_operations op
         JOIN payment_attempts attempt ON attempt.id = op.attempt_id
         WHERE attempt.payment_intent_id = $1",
    )
    .bind(&intent_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(provider_id, "psp-b");
    assert_eq!(routing_version, 3);
    assert_eq!(reason, "merchant_routing_override");
}
