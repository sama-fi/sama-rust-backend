//! Jupiter quotes, used for two things only (PRD 6.2): the comparison shown next to a SAMA quote, and the Gap Monitor.
//! Execution of leftovers (FR-B5) comes later and lives in the engine.
//!
//! [CEK] Endpoint and field names follow Jupiter's public quote API as understood on 6 Dec 2026; confirm against the
//! version the team picks (and whether an API key is now required) before relying on it.

use async_trait::async_trait;
use sama_types::{Address, Atoms};
use serde::Deserialize;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub struct JupiterQuote {
    pub in_amount: Atoms,
    pub out_amount: Atoms,
    /// Percent, as Jupiter reports it.
    pub price_impact_pct: f64,
    /// First route label, for display ("Orca", "Raydium"...).
    pub route: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum JupiterError {
    #[error("Jupiter request failed: {0}")]
    Http(String),
    #[error("Jupiter answered HTTP {0}")]
    Status(u16),
    #[error("Jupiter sent an unreadable quote: {0}")]
    Parse(String),
}

#[async_trait]
pub trait QuoteSource: Send + Sync {
    async fn quote(&self, input: &Address, output: &Address, amount: Atoms, slippage_bps: u16) -> Result<JupiterQuote, JupiterError>;
}

#[derive(Clone, Debug)]
pub struct JupiterConfig {
    pub base_url: String,
    pub api_key: Option<String>,
    pub timeout: Duration,
}

impl JupiterConfig {
    pub fn new(base_url: impl Into<String>, api_key: Option<String>) -> Self {
        Self { base_url: base_url.into(), api_key, timeout: Duration::from_millis(1500) }
    }
}

pub struct Jupiter {
    http: reqwest::Client,
    cfg: JupiterConfig,
}

impl Jupiter {
    pub fn new(cfg: JupiterConfig) -> Result<Self, JupiterError> {
        let http = reqwest::Client::builder().timeout(cfg.timeout).user_agent("sama-backend").build().map_err(|e| JupiterError::Http(e.to_string()))?;
        Ok(Self { http, cfg })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Raw {
    in_amount: String,
    out_amount: String,
    price_impact_pct: Option<String>,
    #[serde(default)]
    route_plan: Vec<Step>,
}
#[derive(Deserialize)]
struct Step {
    #[serde(rename = "swapInfo")]
    swap_info: Option<Info>,
}
#[derive(Deserialize)]
struct Info {
    label: Option<String>,
}

#[async_trait]
impl QuoteSource for Jupiter {
    async fn quote(&self, input: &Address, output: &Address, amount: Atoms, slippage_bps: u16) -> Result<JupiterQuote, JupiterError> {
        let url = format!("{}/quote", self.cfg.base_url.trim_end_matches('/'));
        let mut req = self.http.get(url).query(&[("inputMint", input.as_str()), ("outputMint", output.as_str()), ("amount", &amount.0.to_string()), ("slippageBps", &slippage_bps.to_string())]);
        if let Some(k) = &self.cfg.api_key {
            req = req.header("x-api-key", k);
        }
        let res = req.send().await.map_err(|e| JupiterError::Http(e.to_string()))?;
        if !res.status().is_success() {
            return Err(JupiterError::Status(res.status().as_u16()));
        }
        let raw: Raw = res.json().await.map_err(|e| JupiterError::Parse(e.to_string()))?;
        let parse = |s: &str| s.parse::<u64>().map(Atoms).map_err(|_| JupiterError::Parse(format!("bad amount `{s}`")));
        Ok(JupiterQuote {
            in_amount: parse(&raw.in_amount)?,
            out_amount: parse(&raw.out_amount)?,
            price_impact_pct: raw.price_impact_pct.and_then(|p| p.parse::<f64>().ok()).unwrap_or(0.0) * 100.0,
            route: raw.route_plan.into_iter().find_map(|s| s.swap_info.and_then(|i| i.label)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn mint(b: u8) -> Address {
        Address::from_bytes([b; 32])
    }

    #[tokio::test]
    async fn reads_a_quote() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/quote"))
            .and(query_param("amount", "50000000"))
            .and(query_param("slippageBps", "50"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"inAmount":"50000000","outAmount":"24200000","priceImpactPct":"0.0004","routePlan":[{"swapInfo":{"label":"Orca"}}]}"#,
            ))
            .mount(&server)
            .await;
        let j = Jupiter::new(JupiterConfig::new(server.uri(), None)).unwrap();
        let q = j.quote(&mint(1), &mint(2), Atoms(50_000_000), 50).await.unwrap();
        assert_eq!(q.out_amount, Atoms(24_200_000));
        assert_eq!(q.route.as_deref(), Some("Orca"));
        assert!((q.price_impact_pct - 0.04).abs() < 1e-9);
    }

    #[tokio::test]
    async fn errors_are_typed() {
        let server = MockServer::start().await;
        Mock::given(method("GET")).respond_with(ResponseTemplate::new(503)).mount(&server).await;
        let j = Jupiter::new(JupiterConfig::new(server.uri(), None)).unwrap();
        assert!(matches!(j.quote(&mint(1), &mint(2), Atoms(1), 50).await, Err(JupiterError::Status(503))));
    }
}
