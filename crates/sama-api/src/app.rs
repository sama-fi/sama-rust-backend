//! The router: `/healthz` and `/readyz` at the root, everything else under `/v1`.

use crate::error::{ApiError, ErrorCode};
use crate::{request_id, routes, state::AppState};
use axum::extract::DefaultBodyLimit;
use axum::middleware;
use axum::routing::{get, post};
use axum::Router;
use std::sync::Arc;
use axum::http::HeaderValue;
use tower_http::cors::{AllowOrigin, Any, CorsLayer};
use tower_http::timeout::TimeoutLayer;
use std::time::Duration;

async fn fallback() -> ApiError {
    ApiError::new(ErrorCode::NotFound, "No such endpoint.")
}

/// Browser origins allowed to call the API: `SAMA_ALLOWED_ORIGINS` (comma separated). Unset means any origin, which is
/// only acceptable for local development; the deployed service sets it to the app origin.
fn cors() -> CorsLayer {
    let base = CorsLayer::new().allow_methods(Any).allow_headers(Any).expose_headers([axum::http::HeaderName::from_static("x-request-id")]);
    match std::env::var("SAMA_ALLOWED_ORIGINS") {
        Ok(list) if !list.trim().is_empty() => {
            let origins: Vec<HeaderValue> = list.split(',').filter_map(|o| HeaderValue::from_str(o.trim()).ok()).collect();
            base.allow_origin(AllowOrigin::list(origins))
        }
        _ => base.allow_origin(Any),
    }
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
        .layer(cors())
        .layer(middleware::from_fn(request_id::layer))
        .with_state(state)
}
