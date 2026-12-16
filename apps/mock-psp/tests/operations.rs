use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header},
};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const TOKEN: &str = "integration-test-only-service-token";

async fn request(
    app: &Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let mut request = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(token) = token {
        request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }

    let response = app
        .clone()
        .oneshot(request.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 4096).await.unwrap();

    (status, serde_json::from_slice(&body).unwrap())
}

#[sqlx::test]
async fn charge_is_authenticated_atomic_and_idempotent(pool: PgPool) {
    let app = fluxpay_mock_psp::router(pool.clone(), TOKEN, None).unwrap();
    let charge = json!({
        "operation_id": "order-123-charge",
        "type": "CHARGE",
        "merchant_ref": "shop-a",
        "amount": 150_000,
        "currency": "IDR",
        "method": "CARD_TEST",
    });
    let post = |payload| request(&app, Method::POST, "/operations", Some(TOKEN), payload);
    let path = "/operations/order-123-charge";

    assert_eq!(
        request(&app, Method::POST, "/operations", None, charge.clone())
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        request(&app, Method::GET, path, Some("wrong"), Value::Null)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        request(&app, Method::GET, path, Some(TOKEN), Value::Null).await,
        (
            StatusCode::NOT_FOUND,
            json!({"error": {"code": "OPERATION_NOT_FOUND"}}),
        )
    );

    let mut invalid = charge.clone();
    invalid["amount"] = json!(0);
    assert_eq!(post(invalid).await.0, StatusCode::BAD_REQUEST);

    sqlx::query("ALTER TABLE operation_events ADD CONSTRAINT force_rollback CHECK (FALSE)")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        post(charge.clone()).await.0,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    assert_eq!(
        request(&app, Method::GET, path, Some(TOKEN), Value::Null)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    sqlx::query("ALTER TABLE operation_events DROP CONSTRAINT force_rollback")
        .execute(&pool)
        .await
        .unwrap();

    let (first, second) = tokio::join!(post(charge.clone()), post(charge.clone()));
    let (created, replay) = if first.0 == StatusCode::CREATED {
        (first, second)
    } else {
        (second, first)
    };
    assert_eq!(created.0, StatusCode::CREATED);
    assert_eq!(replay, (StatusCode::OK, created.1.clone()));
    assert_eq!(created.1["status"], "SUCCEEDED");
    assert_eq!(created.1["version"], 1);
    assert_eq!(created.1["amount"], 150_000);
    assert!(
        created.1["provider_ref"]
            .as_str()
            .unwrap()
            .parse::<ulid::Ulid>()
            .is_ok()
    );

    let mut mismatch = charge.clone();
    mismatch["amount"] = json!(250_000);
    assert_eq!(
        post(mismatch).await,
        (
            StatusCode::CONFLICT,
            json!({"error": {"code": "OPERATION_CONFLICT"}}),
        )
    );

    let counts: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM operations), (SELECT count(*) FROM operation_events)",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(counts, (1, 1));

    let restarted = fluxpay_mock_psp::router(pool, TOKEN, None).unwrap();
    assert_eq!(
        request(&restarted, Method::GET, path, Some(TOKEN), Value::Null).await,
        (StatusCode::OK, created.1.clone())
    );
    assert_eq!(
        request(&restarted, Method::POST, "/operations", Some(TOKEN), charge).await,
        (StatusCode::OK, created.1)
    );
}

#[sqlx::test]
async fn authorization_accepts_only_one_full_capture_or_void(pool: PgPool) {
    let app = fluxpay_mock_psp::router(pool, TOKEN, None).unwrap();
    let post = |payload| request(&app, Method::POST, "/operations", Some(TOKEN), payload);
    let authorize = json!({
        "operation_id": "authorize-1",
        "type": "AUTHORIZE",
        "merchant_ref": "shop-a",
        "amount": 150_000,
        "currency": "IDR",
        "method": "CARD_TEST",
    });

    let (status, authorization) = post(authorize.clone()).await;
    assert_eq!(status, StatusCode::CREATED);

    let mut capture = authorize;
    capture["operation_id"] = json!("capture-1");
    capture["type"] = json!("CAPTURE");
    capture["authorization_ref"] = authorization["provider_ref"].clone();
    let mut partial = capture.clone();
    partial["amount"] = json!(10_000);
    assert_eq!(post(partial).await.0, StatusCode::CONFLICT);

    let mut void = capture.clone();
    void["operation_id"] = json!("void-1");
    void["type"] = json!("VOID");
    let (captured, voided) = tokio::join!(post(capture.clone()), post(void.clone()));
    let (winner, receipt, loser) = if captured.0 == StatusCode::CREATED {
        (capture, captured.1, voided.0)
    } else {
        assert_eq!(voided.0, StatusCode::CREATED);
        (void, voided.1, captured.0)
    };
    assert_eq!(loser, StatusCode::CONFLICT);
    assert_eq!(post(winner).await, (StatusCode::OK, receipt));
}
