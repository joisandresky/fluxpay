use std::sync::Arc;

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
};
use fluxpay_api::{handlers::routes::build_routes, state::AppState};
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio::sync::Barrier;
use tower::ServiceExt;

async fn get_payment(app: &Router, path: &str, token: Option<&str>) -> (StatusCode, Value) {
    let mut request = Request::get(path);
    if let Some(token) = token {
        request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 16_384).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap())
}

async fn create_payment(
    app: &Router,
    token: Option<&str>,
    idempotency_key: Option<&str>,
    payload: &Value,
) -> (StatusCode, Value) {
    let mut request =
        Request::post("/api/v1/payments").header(header::CONTENT_TYPE, "application/json");
    if let Some(token) = token {
        request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    if let Some(key) = idempotency_key {
        request = request.header("Idempotency-Key", key);
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::from(payload.to_string())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    if status == StatusCode::CREATED {
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    }
    let body = to_bytes(response.into_body(), 16_384).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap())
}

#[sqlx::test(migrations = "../../migrations")]
async fn creates_checkout_atomically_for_the_key_merchant(pool: PgPool) {
    let owner = ulid::Ulid::generate().to_string();
    let merchant = ulid::Ulid::generate().to_string();
    let other_merchant = ulid::Ulid::generate().to_string();
    sqlx::query(
        "INSERT INTO users (id, email, password_hash) VALUES ($1, 'owner@example.test', 'fixture')",
    )
    .bind(&owner)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO merchants (id, name, email) VALUES ($1, 'Owner Shop', 'shop@example.test'), ($2, 'Other Shop', 'other@example.test')")
        .bind(&merchant).bind(&other_merchant).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO merchant_memberships (merchant_id, user_id, role) VALUES ($1, $2, 'owner'), ($3, $2, 'owner')")
        .bind(&merchant).bind(&owner).bind(&other_merchant).execute(&pool).await.unwrap();

    let state = Arc::new(AppState::new(
        &pool,
        "local",
        Vec::new(),
        "https://checkout.example.test",
        [42; 32],
        Default::default(),
    ));
    let app = build_routes(Vec::new()).with_state(state.clone());
    let (_, read_token) = state
        .api_key_uc
        .create(&merchant, &owner, vec!["payments:read".into()])
        .await
        .unwrap();
    let (write_key, write_token) = state
        .api_key_uc
        .create(&merchant, &owner, vec!["payments:write".into()])
        .await
        .unwrap();
    let (_, other_token) = state
        .api_key_uc
        .create(&other_merchant, &owner, vec!["payments:write".into()])
        .await
        .unwrap();
    let payload = json!({
        "order_ref": " order_001 ",
        "amount": 150000,
        "currency": "IDR",
        "capture_mode": "AUTOMATIC",
        "merchant_id": other_merchant,
    });

    for (token, expected) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some("invalid"), StatusCode::UNAUTHORIZED),
        (Some(read_token.as_str()), StatusCode::FORBIDDEN),
    ] {
        assert_eq!(
            create_payment(&app, token, Some("create-1"), &payload)
                .await
                .0,
            expected
        );
    }
    assert_eq!(
        create_payment(&app, Some(&write_token), None, &payload)
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    for (field, value) in [
        ("amount", json!(0)),
        ("amount", json!(1_000_000_001)),
        ("amount", json!(1.5)),
        ("currency", json!("USD")),
        ("order_ref", json!("   ")),
        ("capture_mode", json!("INVALID")),
    ] {
        let mut invalid = payload.clone();
        invalid[field] = value;
        assert_eq!(
            create_payment(&app, Some(&write_token), Some("invalid"), &invalid)
                .await
                .0,
            StatusCode::BAD_REQUEST
        );
    }
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM payment_intents")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0);

    let start = Arc::new(Barrier::new(100));
    let mut attempts = tokio::task::JoinSet::new();
    for _ in 0..100 {
        let app = app.clone();
        let token = write_token.clone();
        let payload = payload.clone();
        let start = start.clone();

        attempts.spawn(async move {
            start.wait().await;
            create_payment(&app, Some(&token), Some("create-1"), &payload).await
        });
    }
    let (status, body) = attempts.join_next().await.unwrap().unwrap();
    assert_eq!(status, StatusCode::CREATED, "{body}");
    while let Some(attempt) = attempts.join_next().await {
        assert_eq!(attempt.unwrap(), (StatusCode::CREATED, body.clone()));
    }
    let counts: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM payment_intents),
                (SELECT count(*) FROM checkout_sessions),
                (SELECT count(*) FROM idempotency_records)",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(counts, (1, 1, 1));

    let payment = &body["data"];
    assert_eq!(payment["status"], "REQUIRES_PAYMENT");
    assert_eq!(payment["order_ref"], "order_001");
    assert_eq!(payment["version"], 1);
    let id = payment["id"].as_str().unwrap();
    assert!(id.parse::<ulid::Ulid>().is_ok());
    let (status, detail) =
        get_payment(&app, &format!("/api/v1/payments/{id}"), Some(&read_token)).await;
    assert_eq!(status, StatusCode::OK);
    for field in ["id", "amount", "status", "expires_at"] {
        assert_eq!(detail["data"][field], payment[field]);
    }
    assert!(detail["data"].get("checkout_url").is_none());
    let token = payment["checkout_url"]
        .as_str()
        .unwrap()
        .strip_prefix("https://checkout.example.test/checkout/")
        .unwrap();
    let stored: (String, i64, String, bool) = sqlx::query_as(
        "SELECT p.merchant_id, p.amount, c.token_hash, p.expires_at = c.expires_at
         FROM payment_intents p JOIN checkout_sessions c ON c.payment_intent_id = p.id WHERE p.id = $1",
    ).bind(id).fetch_one(&pool).await.unwrap();
    assert_eq!(stored.0, merchant);
    assert_eq!(stored.1, 150000);
    use fluxpay_core::application::ports::session_tokenizer::SessionTokenizer;
    assert_eq!(
        stored.2,
        fluxpay_infra::security::session::Sha256SessionTokenizer.hash(token)
    );
    assert_ne!(stored.2, token);
    assert!(stored.3);

    let ciphertext: Vec<u8> =
        sqlx::query_scalar("SELECT encrypted_response FROM idempotency_records WHERE id = $1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(
        !ciphertext
            .windows(token.len())
            .any(|bytes| bytes == token.as_bytes())
    );

    let restarted = build_routes(Vec::new()).with_state(Arc::new(AppState::new(
        &pool,
        "local",
        Vec::new(),
        "https://changed-checkout.example.test",
        [42; 32],
        Default::default(),
    )));
    let mut equivalent = payload.clone();
    equivalent["order_ref"] = json!("order_001");
    equivalent["description"] = Value::Null;
    assert_eq!(
        create_payment(
            &restarted,
            Some(&write_token),
            Some("create-1"),
            &equivalent
        )
        .await,
        (StatusCode::CREATED, body.clone())
    );

    let mut changed = payload.clone();
    changed["amount"] = json!(150001);

    let (status, conflict) =
        create_payment(&app, Some(&write_token), Some("create-1"), &changed).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(conflict["error"]["code"], "IDEMPOTENCY_CONFLICT");

    let (status, duplicate) =
        create_payment(&app, Some(&write_token), Some("different"), &payload).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(duplicate["error"]["code"], "ORDER_ALREADY_EXISTS");
    assert_eq!(
        create_payment(&app, Some(&other_token), Some("create-1"), &payload)
            .await
            .0,
        StatusCode::CREATED
    );

    let mut competing = payload.clone();
    competing["order_ref"] = json!("order-race");
    let start = Barrier::new(2);
    let submit = async |key: &str| {
        start.wait().await;
        create_payment(&app, Some(&write_token), Some(key), &competing).await
    };

    let (first, second) = tokio::join!(submit("race-1"), submit("race-2"));
    let ((_, created), (conflict_status, conflict)) = if first.0 == StatusCode::CREATED {
        (first, second)
    } else {
        assert_eq!(second.0, StatusCode::CREATED);
        (second, first)
    };
    assert_eq!(conflict_status, StatusCode::CONFLICT);
    assert_eq!(conflict["error"]["code"], "ORDER_ALREADY_EXISTS");

    let intents: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM payment_intents WHERE merchant_id = $1 AND order_ref = 'order-race'",
    )
    .bind(&merchant)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(intents, vec![created["data"]["id"].as_str().unwrap()]);

    let checkouts: i64 =
        sqlx::query_scalar("SELECT count(*) FROM checkout_sessions WHERE payment_intent_id = $1")
            .bind(&intents[0])
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(checkouts, 1);

    let claims: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM idempotency_records WHERE merchant_id = $1 AND key IN ('race-1', 'race-2')",
    )
    .bind(&merchant)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(claims, intents);

    sqlx::query(
        "ALTER TABLE checkout_sessions ADD CONSTRAINT force_rollback CHECK (FALSE) NOT VALID",
    )
    .execute(&pool)
    .await
    .unwrap();
    let mut rollback = payload.clone();
    rollback["order_ref"] = json!("rollback");
    assert_eq!(
        create_payment(&app, Some(&write_token), Some("rollback"), &rollback)
            .await
            .0,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM payment_intents WHERE order_ref = 'rollback'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count, 0);
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM idempotency_records WHERE key = 'rollback'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count, 0);
    sqlx::query("ALTER TABLE checkout_sessions DROP CONSTRAINT force_rollback")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        create_payment(&app, Some(&write_token), Some("rollback"), &rollback)
            .await
            .0,
        StatusCode::CREATED
    );

    state
        .api_key_uc
        .revoke(&merchant, &owner, &write_key.id)
        .await
        .unwrap();
    assert_eq!(
        create_payment(&app, Some(&write_token), Some("create-1"), &payload)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn reads_only_merchant_payments_and_pages_tied_timestamps(pool: PgPool) {
    sqlx::raw_sql(
        "INSERT INTO users (id, email, password_hash) VALUES ('owner', 'owner@example.test', 'fixture');
         INSERT INTO merchants (id, name, email) VALUES
           ('a', 'Shop A', 'a@example.test'), ('b', 'Shop B', 'b@example.test');
         INSERT INTO merchant_memberships (merchant_id, user_id, role) VALUES
           ('a', 'owner', 'owner'), ('b', 'owner', 'owner');
         INSERT INTO payment_intents (id, merchant_id, order_ref, amount, currency, capture_mode, status, version, created_at, expires_at)
         VALUES
           ('01ARZ3NDEKTSV4RRFFQ69G5FA1', 'a', 'older', 1000, 'IDR', 'AUTOMATIC', 'REQUIRES_PAYMENT', 1, '2026-12-01T08:00:00Z', '2026-12-01T08:30:00Z'),
           ('01ARZ3NDEKTSV4RRFFQ69G5FA2', 'a', 'tie-view', 2000, 'IDR', 'MANUAL', 'AUTHORIZED', 1, '2026-12-02T08:00:00Z', '2026-12-02T08:30:00Z'),
           ('01ARZ3NDEKTSV4RRFFQ69G5FA3', 'a', 'tie-top', 3000, 'IDR', 'AUTOMATIC', 'REQUIRES_PAYMENT', 1, '2026-12-02T08:00:00Z', '2026-12-02T08:30:00Z'),
           ('01ARZ3NDEKTSV4RRFFQ69G5FA4', 'b', 'other-shop', 4000, 'IDR', 'AUTOMATIC', 'REQUIRES_PAYMENT', 1, '2026-12-03T08:00:00Z', '2026-12-03T08:30:00Z');",
    ).execute(&pool).await.unwrap();

    let state = Arc::new(AppState::new(
        &pool,
        "local",
        Vec::new(),
        "https://checkout.example.test",
        [42; 32],
        Default::default(),
    ));
    let app = build_routes(Vec::new()).with_state(state.clone());
    let (read_key, token) = state
        .api_key_uc
        .create("a", "owner", vec!["payments:read".into()])
        .await
        .unwrap();
    let (_, write_token) = state
        .api_key_uc
        .create("a", "owner", vec!["payments:write".into()])
        .await
        .unwrap();

    let first_path = "/api/v1/payments?limit=1";
    let (status, first) = get_payment(&app, first_path, Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first["data"].as_array().unwrap().len(), 1);
    assert_eq!(first["data"][0]["order_ref"], "tie-top");
    let cursor = first["next_cursor"].as_str().unwrap();
    let (status, second) = get_payment(
        &app,
        &format!("/api/v1/payments?limit=2&cursor={cursor}"),
        Some(&token),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(second["data"].as_array().unwrap().len(), 2);
    assert_eq!(second["data"][0]["order_ref"], "tie-view");
    assert_eq!(second["data"][1]["order_ref"], "older");
    assert!(second["next_cursor"].is_null());

    let (status, filtered) = get_payment(
        &app,
        "/api/v1/payments?status=AUTHORIZED&created_from=2026-12-02T08:00:00Z&created_before=2026-12-03T08:00:00Z&order_ref=tie-view",
        Some(&token),
    ).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(filtered["data"].as_array().unwrap().len(), 1);
    assert_eq!(filtered["data"][0]["order_ref"], "tie-view");
    for query in [
        "order_ref=other-shop",
        "order_ref=tie-top&status=AUTHORIZED",
        "created_before=2026-12-01T08:00:00Z",
    ] {
        let (status, filtered) =
            get_payment(&app, &format!("/api/v1/payments?{query}"), Some(&token)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(filtered, json!({"data": [], "next_cursor": null}));
    }
    let outside = "/api/v1/payments/01ARZ3NDEKTSV4RRFFQ69G5FA4";
    let missing = "/api/v1/payments/01ARZ3NDEKTSV4RRFFQ69G5FA5";
    for path in [outside, missing] {
        let (status, body) = get_payment(&app, path, Some(&token)).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["error"]["code"], "NOT_FOUND");
    }
    for invalid in [
        "limit=0",
        "limit=101",
        "cursor=not-a-cursor",
        "status=PAID",
        "created_from=bad",
        "created_from=2026-12-03T08:00:00Z&created_before=2026-12-02T08:00:00Z",
    ] {
        let (status, body) =
            get_payment(&app, &format!("/api/v1/payments?{invalid}"), Some(&token)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"]["code"], "INVALID_PAYMENT_QUERY");
    }
    assert_eq!(
        get_payment(&app, first_path, None).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        get_payment(&app, first_path, Some(&write_token)).await.0,
        StatusCode::FORBIDDEN
    );
    state
        .api_key_uc
        .revoke("a", "owner", &read_key.id)
        .await
        .unwrap();
    assert_eq!(
        get_payment(&app, first_path, Some(&token)).await.0,
        StatusCode::UNAUTHORIZED
    );
}
