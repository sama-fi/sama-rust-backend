//! Errors: one stable `code` per failure (API contract section 22), one HTTP status per code, one body shape.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Serialize;
use ts_rs::TS;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[ts(export)]
pub enum ErrorCode {
    BadRequest,
    Unauthenticated,
    TokenExpired,
    SignatureInvalid,
    NonceInvalid,
    Forbidden,
    RegionRestricted,
    NotFound,
    AssetNotFound,
    OrderNotFound,
    BatchNotFound,
    CircleNotFound,
    TxNotFound,
    AddressNotFound,
    IdempotencyKeyReused,
    BatchNotOpen,
    BatchNotFinal,
    OrderAlreadyRegistered,
    ValidationFailed,
    CommitmentMismatch,
    OrderNotOnChain,
    OrderTooLarge,
    OrderTooSmall,
    AssetPaused,
    AssetNotTradable,
    TargetInvalid,
    PortfolioEmpty,
    PriceStale,
    RateLimited,
    Internal,
    UpstreamError,
    UpstreamUnavailable,
    Paused,
    Maintenance,
}

impl ErrorCode {
    pub const ALL: [ErrorCode; 34] = {
        use ErrorCode::*;
        [
            BadRequest, Unauthenticated, TokenExpired, SignatureInvalid, NonceInvalid, Forbidden, RegionRestricted, NotFound, AssetNotFound, OrderNotFound, BatchNotFound, CircleNotFound, TxNotFound,
            AddressNotFound, IdempotencyKeyReused, BatchNotOpen, BatchNotFinal, OrderAlreadyRegistered, ValidationFailed, CommitmentMismatch, OrderNotOnChain, OrderTooLarge, OrderTooSmall, AssetPaused,
            AssetNotTradable, TargetInvalid, PortfolioEmpty, PriceStale, RateLimited, Internal, UpstreamError, UpstreamUnavailable, Paused, Maintenance,
        ]
    };

    pub fn status(self) -> StatusCode {
        use ErrorCode::*;
        match self {
            BadRequest => StatusCode::BAD_REQUEST,
            Unauthenticated | TokenExpired | SignatureInvalid | NonceInvalid => StatusCode::UNAUTHORIZED,
            Forbidden | RegionRestricted => StatusCode::FORBIDDEN,
            NotFound | AssetNotFound | OrderNotFound | BatchNotFound | CircleNotFound | TxNotFound | AddressNotFound => StatusCode::NOT_FOUND,
            IdempotencyKeyReused | BatchNotOpen | BatchNotFinal | OrderAlreadyRegistered => StatusCode::CONFLICT,
            ValidationFailed | CommitmentMismatch | OrderNotOnChain | OrderTooLarge | OrderTooSmall | AssetPaused | AssetNotTradable | TargetInvalid | PortfolioEmpty | PriceStale => StatusCode::UNPROCESSABLE_ENTITY,
            RateLimited => StatusCode::TOO_MANY_REQUESTS,
            Internal => StatusCode::INTERNAL_SERVER_ERROR,
            UpstreamError => StatusCode::BAD_GATEWAY,
            UpstreamUnavailable | Paused | Maintenance => StatusCode::SERVICE_UNAVAILABLE,
        }
    }

    pub fn as_str(self) -> String {
        serde_json::to_value(self).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
    }
}

#[derive(Debug, Serialize, TS)]
#[ts(export)]
pub struct ErrorInner {
    pub code: ErrorCode,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "unknown")]
    pub details: Option<serde_json::Value>,
    pub request_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "number")]
    pub retry_after_ms: Option<u64>,
}

#[derive(Debug, Serialize, TS)]
#[ts(export)]
pub struct ErrorBody {
    pub error: ErrorInner,
}

#[derive(Debug)]
pub struct ApiError {
    pub code: ErrorCode,
    pub message: String,
    pub details: Option<serde_json::Value>,
    pub retry_after_ms: Option<u64>,
    /// Logged, never sent: only for `Internal`.
    source: Option<anyhow::Error>,
}

impl ApiError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self { code, message: message.into(), details: None, retry_after_ms: None, source: None }
    }
    pub fn with_details(mut self, details: serde_json::Value) -> Self {
        self.details = Some(details);
        self
    }
    pub fn retry_after(mut self, ms: u64) -> Self {
        self.retry_after_ms = Some(ms);
        self
    }
    pub fn internal(e: impl Into<anyhow::Error>) -> Self {
        Self { code: ErrorCode::Internal, message: "Something went wrong.".into(), details: None, retry_after_ms: None, source: Some(e.into()) }
    }
    pub fn unauthenticated() -> Self {
        Self::new(ErrorCode::Unauthenticated, "Sign in to continue.")
    }
    pub fn forbidden() -> Self {
        Self::new(ErrorCode::Forbidden, "This belongs to another wallet.")
    }
    pub fn validation(fields: Vec<(&str, &str)>) -> Self {
        let list: Vec<_> = fields.into_iter().map(|(path, message)| serde_json::json!({ "path": path, "message": message })).collect();
        Self::new(ErrorCode::ValidationFailed, "Some fields are not valid.").with_details(serde_json::json!({ "fields": list }))
    }
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::BadRequest, message)
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code.as_str(), self.message)
    }
}
impl std::error::Error for ApiError {}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        if let Some(e) = &self.source {
            tracing::error!(error = ?e, "internal error");
        }
        let status = self.code.status();
        let body = ErrorBody { error: ErrorInner { code: self.code, message: self.message, details: self.details, request_id: crate::request_id::current(), retry_after_ms: self.retry_after_ms } };
        (status, Json(body)).into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_code_has_a_distinct_wire_name_and_a_status() {
        let mut seen = std::collections::HashSet::new();
        for c in ErrorCode::ALL {
            assert!(seen.insert(c.as_str()), "duplicate wire name {}", c.as_str());
            assert!(c.status().as_u16() >= 400);
        }
        assert_eq!(seen.len(), 34);
        assert_eq!(ErrorCode::PriceStale.as_str(), "PRICE_STALE");
        assert_eq!(ErrorCode::TokenExpired.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(ErrorCode::OrderNotOnChain.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[test]
    fn internal_errors_never_leak_their_cause() {
        let e = ApiError::internal(anyhow::anyhow!("password=hunter2 in connection string"));
        assert!(!e.message.contains("hunter2"));
        assert_eq!(e.code.status(), StatusCode::INTERNAL_SERVER_ERROR);
    }
}
