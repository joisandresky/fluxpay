use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const TOKEN: &str = "financial-test-provider-service-token";
const OPERATOR: &str = "financial-test-provider-operator-token";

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
    let body = axum::body::to_bytes(response.into_body(), 65536)
        .await
        .unwrap();
    let value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    (status, value)
}

#[sqlx::test]
async fn refunds_reports_and_faults_are_durable(pool: PgPool) {
    let app = fluxpay_mock_psp::router(pool.clone(), TOKEN, Some(OPERATOR)).unwrap();
    macro_rules! post {
        ($uri:expr, $token:expr, $payload:expr $(,)?) => {
            request(&app, Method::POST, $uri, Some($token), $payload)
        };
    }

    let charge = json!({
        "operation_id": "charge-1",
        "type": "CHARGE",
        "merchant_ref": "shop-a",
        "amount": 150_000,
        "currency": "IDR",
        "method": "CARD_TEST",
    });
    let (status, charged) = post!("/operations", TOKEN, charge.clone()).await;
    assert_eq!(status, StatusCode::CREATED);
    let charge_ref = charged["provider_ref"].as_str().unwrap().to_owned();

    let mut refund = json!({
        "operation_id": "refund-1",
        "type": "REFUND",
        "merchant_ref": "shop-a",
        "amount": 50_000,
        "currency": "IDR",
        "method": "CARD_TEST",
        "related_ref": charge_ref,
    });
    let (status, refunded) = post!("/operations", TOKEN, refund.clone()).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(refunded["status"], "SUCCEEDED");

    refund["amount"] = json!(200_000);
    assert_eq!(
        post!("/operations", TOKEN, refund.clone()).await.0,
        StatusCode::CONFLICT
    );

    // Out-of-band refunds cannot exceed the captured charge.
    let mut excessive = refund.clone();
    excessive["operation_id"] = json!("refund-2");
    excessive["amount"] = json!(60_000);
    let (status, _) = post!("/operations", TOKEN, excessive.clone()).await;
    assert_eq!(status, StatusCode::CREATED);
    excessive["operation_id"] = json!("refund-3");
    excessive["amount"] = json!(50_000);
    assert_eq!(
        post!("/operations", TOKEN, excessive).await.0,
        StatusCode::CONFLICT
    );

    // Report pagination returns stable confirmed operations.
    let (status, first) = request(
        &app,
        Method::GET,
        "/reports?limit=2",
        Some(TOKEN),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first["data"].as_array().unwrap().len(), 2);
    let cursor = first["next_cursor"].as_str().unwrap().to_owned();
    let (status, second) = request(
        &app,
        Method::GET,
        &format!("/reports?limit=2&cursor={cursor}"),
        Some(TOKEN),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let mut ids: Vec<String> = first["data"]
        .as_array()
        .unwrap()
        .iter()
        .chain(second["data"].as_array().unwrap())
        .map(|entry| entry["operation_id"].as_str().unwrap().to_owned())
        .collect();
    ids.sort();
    assert_eq!(ids, vec!["charge-1", "refund-1", "refund-2"]);
    assert!(first["totals"].as_array().unwrap().len() >= 1);

    // Operator fault controls require operator auth.
    let fault = json!({"scenario": "DECLINE", "operation_id": "declined-op"});
    assert_eq!(
        request(
            &app,
            Method::POST,
            "/admin/faults",
            Some(TOKEN),
            fault.clone()
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        post!("/admin/faults", OPERATOR, fault).await.0,
        StatusCode::CREATED
    );

    let mut declined = charge.clone();
    declined["operation_id"] = json!("declined-op");
    let (status, declined_result) = post!("/operations", TOKEN, declined).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(declined_result["status"], "DECLINED");

    // Lost response commits the effect then returns 504.
    post!(
        "/admin/faults",
        OPERATOR,
        json!({"scenario": "LOST_RESPONSE", "operation_id": "lost-op"}),
    )
    .await;
    let mut lost = charge.clone();
    lost["operation_id"] = json!("lost-op");
    assert_eq!(
        post!("/operations", TOKEN, lost).await.0,
        StatusCode::GATEWAY_TIMEOUT
    );
    let (status, found) = request(
        &app,
        Method::GET,
        "/operations/lost-op",
        Some(TOKEN),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(found["status"], "SUCCEEDED");

    // Missing callback suppresses the callback outbox row.
    let before: i64 = sqlx::query_scalar("SELECT count(*) FROM operation_events")
        .fetch_one(&pool)
        .await
        .unwrap();
    post!(
        "/admin/faults",
        OPERATOR,
        json!({"scenario": "MISSING_CALLBACK", "operation_id": "silent-op"}),
    )
    .await;
    let mut silent = charge.clone();
    silent["operation_id"] = json!("silent-op");
    assert_eq!(
        post!("/operations", TOKEN, silent).await.0,
        StatusCode::CREATED
    );
    let after: i64 = sqlx::query_scalar("SELECT count(*) FROM operation_events")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(before, after);

    // Restart preserves results and report data.
    let restarted = fluxpay_mock_psp::router(pool, TOKEN, Some(OPERATOR)).unwrap();
    assert_eq!(
        request(
            &restarted,
            Method::GET,
            "/operations/refund-1",
            Some(TOKEN),
            Value::Null
        )
        .await
        .0,
        StatusCode::OK
    );
}
