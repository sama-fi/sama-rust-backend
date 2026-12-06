//! The one success shape every endpoint returns: `{ data, meta }` (API contract 1.2).

use crate::error::ApiError;
use axum::Json;
use sama_types::Ms;
use serde::Serialize;
use ts_rs::TS;

#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct Attribution {
    pub name: String,
    pub url: String,
}

impl Attribution {
    pub fn coingecko() -> Self {
        Self { name: sama_coingecko::ATTRIBUTION_NAME.into(), url: sama_coingecko::ATTRIBUTION_URL.into() }
    }
}

#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct CursorMeta {
    pub next: Option<String>,
    pub has_more: bool,
}

#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct Meta {
    pub request_id: String,
    #[ts(type = "number")]
    pub as_of: Ms,
    /// Where the numbers came from: `coingecko+chain`, `chain`, `computed`, `mock`...
    pub source: String,
    pub attribution: Option<Attribution>,
    pub cursor: Option<CursorMeta>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub partial: Option<bool>,
}

#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct Envelope<T> {
    pub data: T,
    pub meta: Meta,
}

pub type ApiResult<T> = Result<Json<Envelope<T>>, ApiError>;

pub struct Reply {
    pub source: &'static str,
    pub as_of: Ms,
    pub attribution: Option<Attribution>,
    pub cursor: Option<CursorMeta>,
}

impl Reply {
    pub fn new(source: &'static str, as_of: Ms) -> Self {
        Self { source, as_of, attribution: None, cursor: None }
    }
    pub fn coingecko(mut self) -> Self {
        self.attribution = Some(Attribution::coingecko());
        self
    }
    pub fn wrap<T>(self, data: T) -> Envelope<T> {
        Envelope { data, meta: Meta { request_id: crate::request_id::current(), as_of: self.as_of, source: self.source.into(), attribution: self.attribution, cursor: self.cursor, partial: None } }
    }
    pub fn ok<T>(self, data: T) -> ApiResult<T> {
        Ok(Json(self.wrap(data)))
    }
}
