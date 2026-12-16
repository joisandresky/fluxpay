use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

use fluxpay_telemetry::metrics::{metrics, render as render_metrics};

use axum::{
    BoxError, Json, Router,
    body::Body,
    error_handling::HandleErrorLayer,
    extract::{MatchedPath, Request, State},
    http::{HeaderName, HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use tower::{ServiceBuilder, timeout::TimeoutLayer};
use tower_http::cors::CorsLayer;
use tower_http::trace::{DefaultOnRequest, DefaultOnResponse, TraceLayer};
use tracing::Level;
use ulid::Ulid;

use crate::{
    errors::ApiError,
    handlers::{
        analytics_handler::build_analytics_routes,
        api_key_handler::build_api_key_routes,
        checkout_handler::build_checkout_routes,
        ledger_handler::build_ledger_routes,
        merchant_handler::build_merchant_routes,
        ops_handler::build_ops_routes,
        payment_handler::build_payment_routes,
        payout_handler::build_payout_routes,
        provider_webhook_handler::build_provider_webhook_routes,
        refund_handler::build_refund_routes,
        routing_handler::build_routing_routes,
        settlement_handler::build_settlement_routes,
        user_handler::{build_me_routes, build_user_routes},
        webhook_handler::build_webhook_routes,
    },
    state::AppState,
};

tokio::task_local! {
    pub(crate) static REQUEST_ID: String;
    pub(crate) static TRACE_ID: String;
    pub(crate) static SPAN_ID: String;
    pub(crate) static PARENT_SPAN_ID: Option<String>;
}

pub fn build_routes(cors_origins: Vec<HeaderValue>) -> Router<Arc<AppState>> {
    let cors = CorsLayer::new()
        .allow_origin(cors_origins)
        .allow_methods([
            Method::GET,
            Method::HEAD,
            Method::POST,
            Method::PUT,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([
            header::CONTENT_TYPE,
            header::AUTHORIZATION,
            HeaderName::from_static("idempotency-key"),
        ])
        .allow_credentials(true)
        .expose_headers([
            HeaderName::from_static("x-request-id"),
            HeaderName::from_static("traceparent"),
        ]);

    Router::new()
        .merge(build_checkout_routes())
        .merge(build_analytics_routes())
        .merge(build_ledger_routes())
        .merge(build_routing_routes())
        .merge(build_provider_webhook_routes())
        .merge(build_webhook_routes())
        .nest("/api/v1/ops", build_ops_routes())
        .nest("/api/v1/payments", build_payment_routes())
        .nest("/api/v1/refunds", build_refund_routes())
        .nest("/api/v1/payouts", build_payout_routes())
        .nest("/api/v1/settlements", build_settlement_routes())
        .nest("/api/v1/api-keys", build_api_key_routes())
        .nest("/api/v1/merchants", build_merchant_routes())
        .nest("/api/v1/auth", build_user_routes())
        .nest("/api/v1/me", build_me_routes())
        .route("/metrics", get(metrics_endpoint))
        .route("/health", get(health))
        .route("/ready", get(ready))
        .route("/", get(index_route))
        .fallback(not_found)
        .method_not_allowed_fallback(method_not_allowed)
        .layer(
            ServiceBuilder::new()
                .layer(middleware::from_fn(with_request_id))
                .layer(middleware::from_fn(with_metrics))
                .layer(middleware::from_fn(with_rate_limit))
                .layer(
                    TraceLayer::new_for_http()
                        .make_span_with(|request: &Request<Body>| {
                            let route = request
                                .extensions()
                                .get::<MatchedPath>()
                                .map_or("<unmatched>", MatchedPath::as_str);
                            let trace_id = TRACE_ID.try_with(Clone::clone).unwrap_or_default();
                            REQUEST_ID.with(|id| {
                                tracing::info_span!(
                                    "http_request",
                                    method = %request.method(),
                                    route,
                                    request_id = %id,
                                    trace_id = %trace_id,
                                )
                            })
                        })
                        .on_request(DefaultOnRequest::new().level(Level::INFO))
                        .on_response(DefaultOnResponse::new().level(Level::INFO)),
                )
                .layer(axum::extract::DefaultBodyLimit::max(256 * 1024))
                .layer(cors)
                .layer(HandleErrorLayer::new(|_: BoxError| async {
                    ApiError::RequestTimeout
                }))
                .layer(TimeoutLayer::new(Duration::from_secs(10))),
        )
}

async fn with_request_id(request: Request, next: Next) -> Response {
    let request_id = Ulid::generate().to_string();
    let request_header = HeaderValue::from_str(&request_id).expect("ULID is valid ASCII");
    let incoming = request
        .headers()
        .get("traceparent")
        .and_then(|value| value.to_str().ok())
        .and_then(fluxpay_telemetry::otel::parse_traceparent);
    let (trace_id, parent_span_id) = match incoming {
        Some((trace_id, parent_span_id)) => (trace_id, parent_span_id),
        None => (fluxpay_telemetry::otel::new_trace_id(), None),
    };
    let span_id = fluxpay_telemetry::otel::new_span_id();
    let response_traceparent = fluxpay_telemetry::otel::traceparent(&trace_id, &span_id);
    let trace_header =
        HeaderValue::from_str(&response_traceparent).expect("traceparent is valid ASCII");
    let mut response = REQUEST_ID
        .scope(
            request_id,
            TRACE_ID.scope(
                trace_id,
                SPAN_ID.scope(
                    span_id,
                    PARENT_SPAN_ID.scope(parent_span_id, next.run(request)),
                ),
            ),
        )
        .await;
    response
        .headers_mut()
        .insert("x-request-id", request_header);
    response.headers_mut().insert("traceparent", trace_header);
    response
}

fn rate_limit_value() -> Option<u32> {
    static LIMIT: OnceLock<Option<u32>> = OnceLock::new();
    *LIMIT.get_or_init(|| {
        std::env::var("API_RATE_LIMIT_PER_MINUTE")
            .ok()
            .and_then(|value| value.trim().parse::<u32>().ok())
            .filter(|limit| *limit > 0)
    })
}

fn rate_limit_key(request: &Request) -> String {
    if let Some(authorization) = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
    {
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(authorization.as_bytes());
        let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        return format!("auth:{}", &hex[..24]);
    }
    if let Some(forwarded) = request
        .headers()
        .get("x-forwarded-for")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(',').next())
    {
        return format!("ip:{}", forwarded.trim());
    }
    "local".to_owned()
}

async fn with_rate_limit(request: Request, next: Next) -> Response {
    static WINDOWS: OnceLock<Mutex<HashMap<String, (Instant, u32)>>> = OnceLock::new();
    let local_limit = rate_limit_value();
    let distributed_limit = crate::handlers::rate_limit::distributed_rate_limit_per_minute();
    if local_limit.is_none() && distributed_limit.is_none() {
        return next.run(request).await;
    }
    let key = rate_limit_key(&request);
    if distributed_limit.is_some() {
        if let Some(allowed) = crate::handlers::rate_limit::check_database_limit(&key).await {
            if allowed {
                return next.run(request).await;
            }
            return rate_limited_response();
        }
        // Database limiter unavailable: fall back to the process-local window if configured.
        if local_limit.is_none() {
            return next.run(request).await;
        }
    }
    let Some(limit) = local_limit else {
        return next.run(request).await;
    };
    let now = Instant::now();
    let allowed = {
        let mut windows = WINDOWS
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if windows.len() > 10_000 {
            windows
                .retain(|_, (started, _)| now.duration_since(*started) < Duration::from_secs(60));
        }
        let entry = windows.entry(key).or_insert((now, 0));
        if now.duration_since(entry.0) >= Duration::from_secs(60) {
            *entry = (now, 0);
        }
        if entry.1 >= limit {
            false
        } else {
            entry.1 += 1;
            true
        }
    };
    if allowed {
        return next.run(request).await;
    }
    rate_limited_response()
}

fn rate_limited_response() -> Response {
    let request_id = REQUEST_ID.try_with(Clone::clone).ok();
    let body = Json(serde_json::json!({
        "success": false,
        "error": {
            "code": "RATE_LIMITED",
            "message": "Too many requests; retry later",
            "request_id": request_id,
        }
    }));
    (
        axum::http::StatusCode::TOO_MANY_REQUESTS,
        [(header::RETRY_AFTER, "60")],
        body,
    )
        .into_response()
}

async fn with_metrics(request: Request, next: Next) -> Response {
    let method = request.method().as_str().to_owned();
    let route = request
        .extensions()
        .get::<MatchedPath>()
        .map(|path| path.as_str().to_owned())
        .unwrap_or_else(|| "<unmatched>".to_owned());
    let started = std::time::Instant::now();
    let start_unix_nanos = fluxpay_telemetry::otel::now_unix_nanos();
    let response = next.run(request).await;
    let status = response.status().as_str().to_owned();
    let duration_seconds = started.elapsed().as_secs_f64();
    metrics()
        .http_requests
        .with_label_values(&[&method, &route, &status])
        .inc();
    metrics()
        .http_request_duration
        .with_label_values(&[&method, &route])
        .observe(duration_seconds);
    let trace_id = TRACE_ID.try_with(Clone::clone).unwrap_or_default();
    let span_id = SPAN_ID.try_with(Clone::clone).unwrap_or_default();
    let parent_span_id = PARENT_SPAN_ID.try_with(Clone::clone).unwrap_or_default();
    if !trace_id.is_empty() && !span_id.is_empty() {
        fluxpay_telemetry::otel::record_http_span(
            &trace_id,
            &span_id,
            parent_span_id.as_deref(),
            &method,
            &route,
            &status,
            start_unix_nanos,
            duration_seconds,
        );
    }
    response
}

async fn metrics_endpoint() -> ([(header::HeaderName, &'static str); 1], String) {
    (
        [(
            header::CONTENT_TYPE,
            "text/plain; version=0.0.4; charset=utf-8",
        )],
        render_metrics(),
    )
}

async fn not_found() -> ApiError {
    ApiError::RouteNotFound
}

async fn method_not_allowed() -> ApiError {
    ApiError::MethodNotAllowed
}

async fn index_route() -> &'static str {
    "Welcome to FluxPay!"
}

async fn ready(State(state): State<Arc<AppState>>) -> Response {
    match sqlx::query_scalar::<_, i32>("SELECT 1")
        .fetch_one(&state.db_pool)
        .await
    {
        Ok(_) => (StatusCode::OK, Json(serde_json::json!({"status":"ready"}))).into_response(),
        Err(_) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({"status":"unavailable"})),
        )
            .into_response(),
    }
}

async fn health() -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "status": "ok",
    }))
}

#[cfg(test)]
mod test {
    use super::{AppState, Arc, build_routes};
    use axum::{
        body::{Body, to_bytes},
        http::{Request, StatusCode, header},
    };
    use sqlx::postgres::PgPoolOptions;
    use tower::ServiceExt;

    #[tokio::test]
    async fn unsupported_auth_method_returns_json_and_allow_header() {
        let pool = PgPoolOptions::new()
            .connect_lazy("postgres://localhost/fluxpay")
            .unwrap();
        let response = build_routes(Vec::new())
            .with_state(Arc::new(AppState::new(
                &pool,
                "local",
                Vec::new(),
                "http://localhost:3000",
                [42; 32],
                Default::default(),
            )))
            .oneshot(
                Request::get("/api/v1/auth/logout")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(response.headers()[header::ALLOW], "POST");
        let request_id = response.headers()["x-request-id"]
            .to_str()
            .unwrap()
            .to_owned();
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["success"], false);
        assert_eq!(body["error"]["code"], "METHOD_NOT_ALLOWED");
        assert_eq!(body["error"]["request_id"], request_id);
    }

    #[tokio::test]
    async fn unknown_auth_route_returns_json_not_found() {
        let pool = PgPoolOptions::new()
            .connect_lazy("postgres://localhost/fluxpay")
            .unwrap();
        let response = build_routes(Vec::new())
            .with_state(Arc::new(AppState::new(
                &pool,
                "local",
                Vec::new(),
                "http://localhost:3000",
                [42; 32],
                Default::default(),
            )))
            .oneshot(
                Request::get("/api/v1/auth/missing")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        let request_id = response.headers()["x-request-id"]
            .to_str()
            .unwrap()
            .to_owned();
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["success"], false);
        assert_eq!(body["error"]["code"], "NOT_FOUND");
        assert_eq!(body["error"]["message"], "Route not found");
        assert_eq!(body["error"]["request_id"], request_id);
    }

    #[tokio::test]
    async fn health_returns_ok_json() {
        let request = Request::builder()
            .method("GET")
            .uri("/health")
            .body(Body::empty())
            .unwrap();

        let pool = PgPoolOptions::new()
            .connect_lazy("postgres://localhost/fluxpay")
            .unwrap();
        let response = build_routes(Vec::new())
            .with_state(Arc::new(AppState::new(
                &pool,
                "local",
                Vec::new(),
                "http://localhost:3000",
                [42; 32],
                Default::default(),
            )))
            .oneshot(request)
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");

        let body = to_bytes(response.into_body(), 1024).await.unwrap();

        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();

        assert_eq!(body, serde_json::json!({ "status": "ok"}));
    }

    #[tokio::test]
    async fn json_error_uses_server_request_id() {
        let pool = PgPoolOptions::new()
            .connect_lazy("postgres://localhost/fluxpay")
            .unwrap();
        let request = Request::post("/api/v1/auth/register")
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-request-id", "client-id")
            .body(Body::from("{}"))
            .unwrap();
        let response = build_routes(Vec::new())
            .with_state(Arc::new(AppState::new(
                &pool,
                "local",
                Vec::new(),
                "http://localhost:3000",
                [42; 32],
                Default::default(),
            )))
            .oneshot(request)
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let request_id = response.headers()["x-request-id"]
            .to_str()
            .unwrap()
            .to_owned();
        assert!(request_id.parse::<ulid::Ulid>().is_ok());
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["error"]["request_id"], request_id);
    }

    #[tokio::test]
    async fn cors_preflight_only_allows_configured_origins() {
        let allowed_origin = "http://localhost:5173";
        let pool = PgPoolOptions::new()
            .connect_lazy("postgres://localhost/fluxpay")
            .unwrap();
        let app = build_routes(vec![allowed_origin.parse().unwrap()]).with_state::<()>(Arc::new(
            AppState::new(
                &pool,
                "local",
                Vec::new(),
                "http://localhost:3000",
                [42; 32],
                Default::default(),
            ),
        ));

        for (origin, expected) in [
            (allowed_origin, Some(allowed_origin)),
            ("http://localhost:3000", None),
        ] {
            let request = Request::builder()
                .method("OPTIONS")
                .uri("/api/v1/auth/register")
                .header(header::ORIGIN, origin)
                .header(header::ACCESS_CONTROL_REQUEST_METHOD, "POST")
                .header(header::ACCESS_CONTROL_REQUEST_HEADERS, "content-type")
                .body(Body::empty())
                .unwrap();
            let response = app.clone().oneshot(request).await.unwrap();

            assert!(response.status().is_success());
            assert_eq!(
                response
                    .headers()
                    .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                    .map(|value| value.to_str().unwrap()),
                expected
            );
        }
    }
    #[tokio::test]
    async fn metrics_endpoint_exposes_prometheus_text() {
        let pool = PgPoolOptions::new()
            .connect_lazy("postgres://localhost/fluxpay")
            .unwrap();
        let app = build_routes(Vec::new()).with_state(Arc::new(AppState::new(
            &pool,
            "local",
            Vec::new(),
            "http://localhost:3000",
            [42; 32],
            Default::default(),
        )));
        let response = app
            .clone()
            .oneshot(Request::get("/health").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let response = app
            .oneshot(Request::get("/metrics").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let content_type = response.headers()[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .to_owned();
        assert!(content_type.starts_with("text/plain"));
        let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let text = String::from_utf8(body.to_vec()).unwrap();
        assert!(text.contains("fluxpay_http_requests_total"));
        assert!(text.contains("fluxpay_http_request_duration_seconds"));
    }
}
