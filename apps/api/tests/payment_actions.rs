use std::sync::Arc;

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header},
};
use fluxpay_api::{handlers::routes::build_routes, state::AppState};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

async fn post(app: &Router, path: &str, token: Option<&str>) -> (StatusCode, Value) {
    let mut request = Request::builder().method(Method::POST).uri(path);
    if let Some(token) = token {
        request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 32768).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap())
}

async fn seed_authorized(pool: &PgPool, intent_id: &str, provider_ref: &str) {
    sqlx::query(
        "INSERT INTO payment_intents
         (id, merchant_id, order_ref, amount, currency, capture_mode, status, version, expires_at)
         VALUES ($1, 'merchant', $1, 25000, 'IDR', 'MANUAL', 'AUTHORIZED', 2, now() + interval '1 hour')",
    )
    .bind(intent_id)
    .execute(pool)
    .await
    .unwrap();
    let attempt_id = format!("{intent_id}-attempt");
    sqlx::query(
        "INSERT INTO payment_attempts (id, payment_intent_id, status)
         VALUES ($1, $2, 'AUTHORIZED')",
    )
    .bind(&attempt_id)
    .bind(intent_id)
    .execute(pool)
    .await
    .unwrap();
    let operation_id = format!("{intent_id}-auth");
    sqlx::query(
        "INSERT INTO provider_operations
         (id, attempt_id, provider_id, provider_origin, routing_version, routing_reason, request,
          status, provider_ref, provider_version)
         VALUES ($1, $2, 'psp-a', 'http://127.0.0.1:8081', 1, 'seeded',
                 jsonb_build_object('operation_id', $1::text, 'type', 'AUTHORIZE',
                   'merchant_ref', 'merchant', 'amount', 25000, 'currency', 'IDR',
                   'method', 'CARD_TEST'),
                 'SUCCEEDED', $3, 1)",
    )
    .bind(&operation_id)
    .bind(&attempt_id)
    .bind(provider_ref)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO provider_jobs (operation_id, state, lease_token, lease_until)
         VALUES ($1, 'DONE', NULL, NULL)",
    )
    .bind(&operation_id)
    .execute(pool)
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn capture_and_cancel_routes_enqueue_provider_actions(pool: PgPool) {
    let owner = ulid::Ulid::generate().to_string();
    sqlx::query(
        "INSERT INTO users (id, email, password_hash) VALUES ($1, 'owner@example.test', 'fixture')",
    )
    .bind(&owner)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::raw_sql(
        "INSERT INTO merchants (id, name, email) VALUES
            ('merchant', 'Shop', 'shop@example.test'),
            ('other', 'Other', 'other@example.test');
         INSERT INTO merchant_memberships (merchant_id, user_id, role) VALUES
            ('merchant', (SELECT id FROM users LIMIT 1), 'owner'),
            ('other', (SELECT id FROM users LIMIT 1), 'owner');",
    )
    .execute(&pool)
    .await
    .unwrap();

    let state = Arc::new(AppState::new(
        &pool,
        "test",
        vec![],
        "http://127.0.0.1:8080",
        [7; 32],
        Default::default(),
    ));
    let app = build_routes(vec![]).with_state(state.clone());
    let (_, write_token) = state
        .api_key_uc
        .create("merchant", &owner, vec!["payments:write".into()])
        .await
        .unwrap();
    let (_, read_token) = state
        .api_key_uc
        .create("merchant", &owner, vec!["payments:read".into()])
        .await
        .unwrap();
    let (_, other_token) = state
        .api_key_uc
        .create("other", &owner, vec!["payments:write".into()])
        .await
        .unwrap();

    seed_authorized(&pool, "capture-me", "auth-capture").await;
    seed_authorized(&pool, "cancel-me", "auth-cancel").await;
    sqlx::query(
        "INSERT INTO payment_intents
         (id, merchant_id, order_ref, amount, currency, capture_mode, status, version, expires_at)
         VALUES ('open', 'merchant', 'open', 5000, 'IDR', 'AUTOMATIC', 'REQUIRES_PAYMENT', 1, now() + interval '1 hour')",
    )
    .execute(&pool)
    .await
    .unwrap();

    for (path, token, status) in [
        (
            "/api/v1/payments/capture-me/capture",
            None,
            StatusCode::UNAUTHORIZED,
        ),
        (
            "/api/v1/payments/capture-me/capture",
            Some(read_token.as_str()),
            StatusCode::FORBIDDEN,
        ),
        (
            "/api/v1/payments/capture-me/capture",
            Some(other_token.as_str()),
            StatusCode::NOT_FOUND,
        ),
        (
            "/api/v1/payments/open/capture",
            Some(write_token.as_str()),
            StatusCode::CONFLICT,
        ),
        (
            "/api/v1/payments/missing/cancel",
            Some(write_token.as_str()),
            StatusCode::NOT_FOUND,
        ),
    ] {
        assert_eq!(post(&app, path, token).await.0, status, "{path}");
    }

    let (status, body) = post(
        &app,
        "/api/v1/payments/capture-me/capture",
        Some(&write_token),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    assert!(body["data"]["operation_id"].as_str().is_some());
    let kind: String = sqlx::query_scalar(
        "SELECT request->>'type' FROM provider_operations WHERE attempt_id = 'capture-me-attempt' AND request->>'type' = 'CAPTURE'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(kind, "CAPTURE");

    let (status, body) = post(
        &app,
        "/api/v1/payments/cancel-me/cancel",
        Some(&write_token),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    assert!(body["data"]["operation_id"].as_str().is_some());
    let kind: String = sqlx::query_scalar(
        "SELECT request->>'type' FROM provider_operations WHERE attempt_id = 'cancel-me-attempt' AND request->>'type' = 'VOID'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(kind, "VOID");

    let (status, body) = post(&app, "/api/v1/payments/open/cancel", Some(&write_token)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["data"]["status"], json!("CANCELED"));
    assert_eq!(body["data"]["operation_id"], json!(null));
}
