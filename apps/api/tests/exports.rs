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

async fn request(
    app: &Router,
    method: Method,
    path: &str,
    cookie: Option<&str>,
    origin: Option<&str>,
    idem: Option<&str>,
    payload: Option<Value>,
) -> (StatusCode, HeaderMap, String) {
    let mut builder = Request::builder().method(method).uri(path);
    if let Some(cookie) = cookie {
        builder = builder.header(header::COOKIE, cookie);
    }
    if let Some(origin) = origin {
        builder = builder.header(header::ORIGIN, origin);
    }
    if let Some(idem) = idem {
        builder = builder.header("Idempotency-Key", idem);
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
    let text = String::from_utf8(to_bytes(body, 131_072).await.unwrap().to_vec()).unwrap();
    (parts.status, parts.headers, text)
}

#[sqlx::test(migrations = "../../migrations")]
async fn merchant_csv_exports_are_scoped_and_formula_safe(pool: PgPool) {
    let origins = vec![ORIGIN.parse().unwrap()];
    let state = Arc::new(AppState::new_with_config(
        &pool,
        "local",
        origins.clone(),
        "http://localhost:5173",
        [6; 32],
        ProviderRouting::from_json("", |_| None).unwrap(),
        0,
        vec![],
        None,
    ));
    let app = build_routes(origins).with_state(state);

    let register_login = async |email: &str| {
        let credentials = json!({"email": email, "password": "sandbox-test-password"});
        assert_eq!(
            request(
                &app,
                Method::POST,
                "/api/v1/auth/register",
                None,
                Some(ORIGIN),
                None,
                Some(credentials.clone())
            )
            .await
            .0,
            StatusCode::CREATED
        );
        let (status, headers, _) = request(
            &app,
            Method::POST,
            "/api/v1/auth/login",
            None,
            Some(ORIGIN),
            None,
            Some(credentials),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        headers[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_owned()
    };
    let owner = register_login("export-owner@example.test").await;
    let (status, _, body) = request(
        &app,
        Method::POST,
        "/api/v1/merchants",
        Some(&owner),
        Some(ORIGIN),
        None,
        Some(json!({"name": "Export Shop", "email": "export-shop@example.test"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let merchant_id = serde_json::from_str::<Value>(&body).unwrap()["data"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let path = format!("/api/v1/payments?merchant_id={merchant_id}");
    let (status, _, created) = request(
        &app,
        Method::POST,
        &path,
        Some(&owner),
        Some(ORIGIN),
        Some("export-create-1"),
        Some(json!({
            "order_ref": "=SUM(A1:A2)",
            "amount": 1000,
            "currency": "IDR",
            "capture_mode": "AUTOMATIC",
            "description": "formula-test"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let (status, _, _) = request(
        &app,
        Method::POST,
        &format!("/api/v1/payments?merchant_id={merchant_id}"),
        Some(&owner),
        Some(ORIGIN),
        Some("export-create-2"),
        Some(json!({
            "order_ref": "plain-order",
            "amount": 2000,
            "currency": "IDR",
            "capture_mode": "AUTOMATIC"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    for (endpoint, filename, expected) in [
        ("payments/export", "payments.csv", "'=SUM(A1:A2)"),
        (
            "refunds/export",
            "refunds.csv",
            "id,payment_id,amount,currency",
        ),
        ("settlements/export", "settlements.csv", "id,provider_id"),
        ("payouts/export", "payouts.csv", "id,amount,currency,status"),
    ] {
        let (status, headers, body) = request(
            &app,
            Method::GET,
            &format!("/api/v1/{endpoint}?merchant_id={merchant_id}"),
            Some(&owner),
            None,
            None,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{endpoint}: {body}");
        assert_eq!(headers[header::CONTENT_TYPE], "text/csv; charset=utf-8");
        assert!(
            headers[header::CONTENT_DISPOSITION]
                .to_str()
                .unwrap()
                .contains(filename)
        );
        assert!(body.contains(expected), "{endpoint}: {body}");
    }
}
