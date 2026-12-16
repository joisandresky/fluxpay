mod auth;
pub mod callback;
mod dto;
mod error;
mod handlers;
mod store;

use anyhow::ensure;
use axum::{
    Json, Router,
    extract::DefaultBodyLimit,
    middleware,
    routing::{get, post},
};
use sqlx::PgPool;

use auth::{authorize, token_hash};
use handlers::{configure_fault, confirm_operation, create_operation, get_operation, reports};

pub fn router(
    pool: PgPool,
    service_token: &str,
    operator_token: Option<&str>,
) -> anyhow::Result<Router> {
    // Keep health unauthenticated while protecting operational routes.
    let routes = Router::new()
        .route(
            "/health",
            get(|| async { Json(serde_json::json!({"status": "ok"})) }),
        )
        .merge(
            Router::new()
                .route("/operations", post(create_operation))
                .route("/operations/{operation_id}", get(get_operation))
                .route("/reports", get(reports))
                .route_layer(middleware::from_fn_with_state(
                    token_hash(service_token)?,
                    authorize,
                )),
        );

    let routes = if let Some(token) = operator_token {
        ensure!(
            token != service_token,
            "operator and service tokens must differ"
        );
        routes.merge(
            Router::new()
                .route(
                    "/admin/operations/{operation_id}/confirm",
                    post(confirm_operation),
                )
                .route("/admin/faults", post(configure_fault))
                .route_layer(middleware::from_fn_with_state(
                    token_hash(token)?,
                    authorize,
                )),
        )
    } else {
        routes
    };

    Ok(routes.layer(DefaultBodyLimit::max(4096)).with_state(pool))
}
