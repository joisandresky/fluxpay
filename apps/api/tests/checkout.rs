use std::sync::Arc;

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header},
};
use fluxpay_api::{handlers::routes::build_routes, state::AppState};
use fluxpay_core::application::ports::session_tokenizer::SessionTokenizer;
use fluxpay_infra::{
    provider_routing::ProviderRouting, provider_worker::ProviderWorker,
    repositories::pg_provider_jobs::PgProviderJobs, security::session::Sha256SessionTokenizer,
};
use serde_json::{Value, json};
use sqlx::{PgPool, postgres::PgPoolOptions};
use tokio::net::TcpListener;
use tower::ServiceExt;

const SERVICE: &str = "checkout-test-provider-service-key";
const OPERATOR: &str = "checkout-test-provider-operator-key";

async fn request(
    app: &Router,
    method: Method,
    path: &str,
    token: Option<&str>,
    data: Value,
) -> (StatusCode, String) {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(token) = token {
        request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::from(data.to_string())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 32768).await.unwrap();
    (status, String::from_utf8(body.to_vec()).unwrap())
}

async fn checkout(pool: &PgPool, id: &str, mode: &str, expired: bool) -> String {
    sqlx::query(
        "INSERT INTO payment_intents
         (id, merchant_id, order_ref, amount, currency, capture_mode, status, version, expires_at)
         VALUES ($1, 'store', $1, 12000, 'IDR', $2, 'REQUIRES_PAYMENT', 1, now() + make_interval(secs => $3))",
    )
    .bind(id).bind(mode).bind(if expired { -60.0 } else { 3600.0 })
    .execute(pool).await.unwrap();

    let token = Sha256SessionTokenizer.generate().unwrap();
    sqlx::query(
        "INSERT INTO checkout_sessions (id, payment_intent_id, token_hash, expires_at)
         SELECT id, id, $2, expires_at FROM payment_intents WHERE id = $1",
    )
    .bind(id)
    .bind(Sha256SessionTokenizer.hash(&token))
    .execute(pool)
    .await
    .unwrap();
    token
}

#[sqlx::test(migrations = "../../migrations")]
async fn hosted_checkout_runs_card_va_and_qr(pool: PgPool) {
    sqlx::raw_sql(
        "INSERT INTO merchants (id, name, email) VALUES ('store', 'Store', 'store@example.test');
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
    let provider = format!("http://{}", listener.local_addr().unwrap());
    let psp_router = psp.clone();
    let server = tokio::spawn(async move { axum::serve(listener, psp_router).await.unwrap() });

    let config = || {
        ProviderRouting::from_json(
        &json!({"version":1,"providers":[{
            "id":"psp","base_url":provider,"enabled":true,"priority":1,"token_env":"PSP_SERVICE_TOKEN",
            "capabilities":[
                {"method":"CARD_TEST","capture_mode":"AUTOMATIC"},
                {"method":"VA_TEST","capture_mode":"AUTOMATIC"},
                {"method":"QR_TEST","capture_mode":"AUTOMATIC"}
            ]
        }]}).to_string(),
        |_| Some(SERVICE.into()),
    ).unwrap()
    };
    let state = Arc::new(AppState::new(
        &pool,
        "test",
        vec![],
        "http://127.0.0.1:8080",
        [1; 32],
        config(),
    ));
    let app = build_routes(vec![]).with_state(state);
    let jobs = PgProviderJobs::new(pool.clone());
    let routing = config();
    let worker = ProviderWorker::new().unwrap();
    let run = async || {
        let job = jobs.claim().await.unwrap().unwrap();
        let receipt = worker.dispatch(&routing, &job).await.unwrap();
        assert!(jobs.finish(&job, Some(receipt)).await.unwrap());
    };

    for method in ["CARD_TEST", "VA_TEST", "QR_TEST"] {
        let token = checkout(&pool, method, "AUTOMATIC", false).await;
        let api = format!("/api/v1/checkout/{token}");
        let page = app
            .clone()
            .oneshot(
                Request::get(format!("/checkout/{token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(page.status(), StatusCode::OK);
        assert_eq!(page.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(page.headers()["referrer-policy"], "no-referrer");
        let html = to_bytes(page.into_body(), 32768).await.unwrap();
        assert!(String::from_utf8_lossy(&html).contains("FluxPay Checkout"));

        let confirm = format!("{api}/confirm");
        let submit = || request(&app, Method::POST, &confirm, None, json!({"method":method}));
        let (first, second) = tokio::join!(submit(), submit());
        assert!(
            (first.0 == StatusCode::ACCEPTED && second.0 == StatusCode::CONFLICT)
                || (second.0 == StatusCode::ACCEPTED && first.0 == StatusCode::CONFLICT)
        );

        run().await;
        let status_path = format!("{api}/status");
        let (_, pending) = request(&app, Method::GET, &status_path, None, Value::Null).await;
        let pending: Value = serde_json::from_str(&pending).unwrap();
        if method == "CARD_TEST" {
            assert_eq!(pending["status"], "SUCCEEDED");
            continue;
        }
        assert_eq!(pending["status"], "PROCESSING");
        let reference = pending["reference"].as_str().unwrap();
        if method == "QR_TEST" {
            let (status, svg) =
                request(&app, Method::GET, &format!("{api}/qr"), None, Value::Null).await;
            assert_eq!(status, StatusCode::OK);
            assert!(svg.starts_with("<svg"));
        }

        let completion = format!("/admin/operations/{reference}/confirm");
        assert_eq!(
            request(&psp, Method::POST, &completion, Some(SERVICE), Value::Null)
                .await
                .0,
            StatusCode::UNAUTHORIZED
        );
        for _ in 0..2 {
            assert_eq!(
                request(&psp, Method::POST, &completion, Some(OPERATOR), Value::Null)
                    .await
                    .0,
                StatusCode::OK
            );
        }
        sqlx::query("UPDATE provider_jobs SET available_at = now() WHERE operation_id = $1")
            .bind(reference)
            .execute(&pool)
            .await
            .unwrap();
        run().await;
        let (_, completed) = request(&app, Method::GET, &status_path, None, Value::Null).await;
        assert_eq!(
            serde_json::from_str::<Value>(&completed).unwrap()["status"],
            "SUCCEEDED"
        );
    }

    let expired = checkout(&pool, "expired", "AUTOMATIC", true).await;
    assert_eq!(
        request(
            &app,
            Method::POST,
            &format!("/api/v1/checkout/{expired}/confirm"),
            None,
            json!({"method":"CARD_TEST"})
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let manual = checkout(&pool, "manual", "MANUAL", false).await;
    assert_eq!(
        request(
            &app,
            Method::POST,
            &format!("/api/v1/checkout/{manual}/confirm"),
            None,
            json!({"method":"VA_TEST"})
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );

    let counts: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM operations), (SELECT count(*) FROM operation_events)",
    )
    .fetch_one(&psp_pool)
    .await
    .unwrap();
    assert_eq!(counts, (3, 3));
    server.abort();
}
