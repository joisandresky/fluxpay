use std::sync::Arc;

use axum::{
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header},
};
use fluxpay_api::{
    handlers::routes::build_routes,
    state::{AppState, OperatorCredential, OperatorRole},
};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tower::ServiceExt;

fn credential(actor: &str, role: OperatorRole, token: &str) -> OperatorCredential {
    OperatorCredential {
        actor: actor.to_owned(),
        role,
        token_hash: Sha256::digest(token.as_bytes()).into(),
    }
}

async fn call(
    app: &axum::Router,
    method: Method,
    path: &str,
    token: Option<&str>,
) -> (StatusCode, String) {
    let mut request = Request::builder().method(method).uri(path);
    if let Some(token) = token {
        request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 32_768).await.unwrap();
    (status, String::from_utf8(body.to_vec()).unwrap())
}

#[sqlx::test(migrations = "../../migrations")]
async fn operator_tokens_enforce_admin_and_viewer_roles(pool: PgPool) {
    let admin_token = "admin-operator-token-0123456789abcdef";
    let viewer_token = "viewer-operator-token-0123456789abcdef";
    let mut state = AppState::new(
        &pool,
        "local",
        vec![],
        "http://127.0.0.1:8080",
        [11; 32],
        Default::default(),
    );
    state.operator_credentials = vec![
        credential("alice", OperatorRole::Admin, admin_token),
        credential("bob", OperatorRole::Viewer, viewer_token),
    ];
    let app = build_routes(vec![]).with_state(Arc::new(state));

    let (status, _) = call(&app, Method::GET, "/api/v1/ops/audit", Some(viewer_token)).await;
    assert_eq!(status, StatusCode::OK, "viewer can read operator audit");
    let (status, _) = call(&app, Method::GET, "/api/v1/ops/audit", Some(admin_token)).await;
    assert_eq!(status, StatusCode::OK, "admin can read operator audit");
    let (status, _) = call(
        &app,
        Method::GET,
        "/api/v1/ops/audit",
        Some("unknown-token-0123456789abcdefghij"),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, body) = call(
        &app,
        Method::POST,
        "/api/v1/ops/jobs/missing/replay",
        Some(viewer_token),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert!(body.contains("OPERATOR_FORBIDDEN"));
    let (status, _) = call(
        &app,
        Method::POST,
        "/api/v1/ops/jobs/missing/replay",
        Some(admin_token),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "admin passes RBAC and reaches handler"
    );
}
