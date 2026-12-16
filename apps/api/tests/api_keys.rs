use std::sync::Arc;

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header},
};
use fluxpay_api::{handlers::routes::build_routes, state::AppState};
use fluxpay_core::application::errors::CoreUsecaseError;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const ORIGIN: &str = "http://localhost:5173";

async fn request(
    app: &Router,
    method: Method,
    path: &str,
    cookie: Option<&str>,
    body: Value,
) -> (StatusCode, axum::http::HeaderMap, Value) {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::ORIGIN, ORIGIN)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let (parts, body) = response.into_parts();
    let body = to_bytes(body, 16_384).await.unwrap();
    let body = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body).unwrap()
    };
    (parts.status, parts.headers, body)
}

async fn create_account(app: &Router, email: &str) -> (String, String) {
    let credentials = json!({"email": email, "password": "sandbox-test-password"});
    let (status, _, account) = request(
        app,
        Method::POST,
        "/api/v1/auth/register",
        None,
        credentials.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, headers, _) =
        request(app, Method::POST, "/api/v1/auth/login", None, credentials).await;
    assert_eq!(status, StatusCode::OK);
    let cookie = headers[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    (
        account["data"]["id"].as_str().unwrap().to_owned(),
        cookie.to_owned(),
    )
}

async fn create_merchant(app: &Router, cookie: &str, email: &str) -> String {
    let (status, _, merchant) = request(
        app,
        Method::POST,
        "/api/v1/merchants",
        Some(cookie),
        json!({"name": "Test Merchant", "email": email}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    merchant["data"]["id"].as_str().unwrap().to_owned()
}

#[sqlx::test(migrations = "../../migrations")]
async fn keys_are_scoped_to_the_merchant_and_revocable(pool: PgPool) {
    let origins = vec![ORIGIN.parse().unwrap()];
    let state = Arc::new(AppState::new(
        &pool,
        "local",
        origins.clone(),
        "http://localhost:3000",
        [42; 32],
        Default::default(),
    ));
    let app = build_routes(origins).with_state(state.clone());

    let (_, owner) = create_account(&app, "owner@example.test").await;
    let (viewer_id, viewer) = create_account(&app, "viewer@example.test").await;
    let (_, outsider) = create_account(&app, "outsider@example.test").await;
    let merchant_id = create_merchant(&app, &owner, "a@example.test").await;
    let other_id = create_merchant(&app, &outsider, "b@example.test").await;
    sqlx::query(
        "INSERT INTO merchant_memberships (merchant_id, user_id, role) VALUES ($1, $2, 'viewer')",
    )
    .bind(&merchant_id)
    .bind(viewer_id)
    .execute(&pool)
    .await
    .unwrap();

    let keys = format!("/api/v1/api-keys?merchant_id={merchant_id}");
    let scopes = json!({"scopes": ["payments:read"]});
    let (status, _, _) = request(&app, Method::GET, &keys, None, Value::Null).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    for (cookie, expected) in [
        (&viewer, StatusCode::FORBIDDEN),
        (&outsider, StatusCode::NOT_FOUND),
    ] {
        let (status, _, _) = request(&app, Method::POST, &keys, Some(cookie), scopes.clone()).await;
        assert_eq!(status, expected);
        let (status, _, _) = request(&app, Method::GET, &keys, Some(cookie), Value::Null).await;
        assert_eq!(status, expected);
    }
    for invalid in [
        json!([]),
        json!(["unknown"]),
        json!(["payments:read", "payments:read"]),
    ] {
        let (status, _, _) = request(
            &app,
            Method::POST,
            &keys,
            Some(&owner),
            json!({"scopes": invalid}),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    let (status, headers, created) = request(&app, Method::POST, &keys, Some(&owner), scopes).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    let key = &created["data"];
    let key_id = key["id"].as_str().unwrap();
    let token = key["token"].as_str().unwrap();
    assert!(token.starts_with("fp_test_"));
    assert!(key.get("key_hash").is_none());

    let stored_hash: String = sqlx::query_scalar("SELECT key_hash FROM api_keys WHERE id = $1")
        .bind(key_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_ne!(stored_hash, token);

    let authenticated = state
        .api_key_uc
        .authorize(token, "payments:read")
        .await
        .unwrap();
    assert_eq!(authenticated.merchant_id, merchant_id);
    assert!(matches!(
        state.api_key_uc.authorize(token, "payments:write").await,
        Err(CoreUsecaseError::Forbidden)
    ));

    let (status, _, listed) = request(&app, Method::GET, &keys, Some(&owner), Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    let items = listed["data"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], key_id);
    assert!(items[0].get("token").is_none() && items[0].get("key_hash").is_none());

    let revoke = format!("/api/v1/api-keys/{key_id}?merchant_id={merchant_id}");
    let other_revoke = format!("/api/v1/api-keys/{key_id}?merchant_id={other_id}");
    for (method, path) in [(Method::POST, &keys), (Method::DELETE, &revoke)] {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(path.as_str())
                    .header(header::ORIGIN, "http://localhost:5174")
                    .header(header::COOKIE, &owner)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(json!({"scopes": ["payments:read"]}).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        let body = to_bytes(response.into_body(), 16_384).await.unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["error"]["code"], "CSRF_ORIGIN_DENIED");
    }
    let (status, _, _) = request(
        &app,
        Method::DELETE,
        &other_revoke,
        Some(&outsider),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(
        state
            .api_key_uc
            .authorize(token, "payments:read")
            .await
            .is_ok()
    );
    for _ in 0..2 {
        let (status, _, body) =
            request(&app, Method::DELETE, &revoke, Some(&owner), Value::Null).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert!(body.is_null());
    }
    assert!(matches!(
        state.api_key_uc.authorize(token, "payments:read").await,
        Err(CoreUsecaseError::InvalidCredentials)
    ));
}
