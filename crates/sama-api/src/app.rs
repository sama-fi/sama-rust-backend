//! The router: `/healthz` and `/readyz` at the root, everything else under `/v1`.

use crate::error::{ApiError, ErrorCode};
use crate::{request_id, routes, state::AppState};
use axum::extract::DefaultBodyLimit;
use axum::middleware;
use axum::routing::{get, post};
use axum::Router;
use std::sync::Arc;
use tower_http::cors::{Any, CorsLayer};
use tower_http::timeout::TimeoutLayer;
use std::time::Duration;

async fn fallback() -> ApiError {
    ApiError::new(ErrorCode::NotFound, "No such endpoint.")
}

pub fn router(state: Arc<AppState>) -> Router {
    let v1 = Router::new()
        .route("/config", get(routes::config))
        .route("/auth/challenge", post(routes::auth_challenge))
        .route("/auth/session", post(routes::auth_session))
        .route("/auth/refresh", post(routes::auth_refresh))
        .route("/auth/logout", post(routes::auth_logout))
        .route("/me", get(routes::me))
        .route("/assets", get(routes::assets))
        .route("/prices", get(routes::prices))
        .route("/batches/current", get(routes::batch_current))
        .route("/quote", post(routes::quote))
        .route("/orders", post(routes::place_order))
        .route("/orders/{id}", get(routes::not_found_order));

    Router::new()
        .route("/healthz", get(routes::health))
        .route("/readyz", get(routes::ready))
        .nest("/v1", v1)
        .fallback(fallback)
        .layer(DefaultBodyLimit::max(64 * 1024))
        .layer(TimeoutLayer::with_status_code(axum::http::StatusCode::REQUEST_TIMEOUT, Duration::from_secs(10)))
        // CORS is wide open for the skeleton; pin it to the app origins before deploying.
        .layer(CorsLayer::new().allow_origin(Any).allow_methods(Any).allow_headers(Any).expose_headers([axum::http::HeaderName::from_static("x-request-id")]))
        .layer(middleware::from_fn(request_id::layer))
        .with_state(state)
}
