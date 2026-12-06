//! Reference prices from CoinGecko (PRD FR-B2).
//!
//! Rules this crate enforces so callers cannot get them wrong:
//! - A snapshot always carries `fetched_at`; staleness is computed from it, never assumed.
//! - A failed refresh keeps the last good snapshot *and its original timestamp*, so it ages honestly and the API
//!   starts answering `PRICE_STALE` instead of serving old numbers as fresh.
//! - Nothing here invents a price: a coin missing from the response is an error, not a default.
//!
//! [CEK] The endpoint, auth header names and rate limits below follow CoinGecko's public docs as understood on
//! 6 Dec 2026 and must be confirmed against the plan the team actually claims (the PRD gate of 6 Dec).

use async_trait::async_trait;
use rust_decimal::Decimal;
use sama_types::{Money, Ms, Symbol};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::RwLock;

pub const ATTRIBUTION_NAME: &str = "CoinGecko";
pub const ATTRIBUTION_URL: &str = "https://www.coingecko.com";

/// Which symbol is which CoinGecko coin id (from the `assets` table).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoinRef {
    pub symbol: Symbol,
    pub coingecko_id: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PriceRow {
    pub price: Money,
    pub change_24h_pct: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PriceSnapshot {
    pub id: String,
    pub fetched_at: Ms,
    pub prices: BTreeMap<Symbol, PriceRow>,
}

impl PriceSnapshot {
    pub fn age_ms(&self, now: Ms) -> i64 {
        (now - self.fetched_at).max(0)
    }
    pub fn is_stale(&self, now: Ms, max_age_ms: i64) -> bool {
        self.age_ms(now) > max_age_ms
    }
    pub fn price(&self, symbol: &Symbol) -> Option<Money> {
        self.prices.get(symbol).map(|r| r.price)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum PriceError {
    #[error("CoinGecko request failed: {0}")]
    Http(String),
    #[error("CoinGecko answered HTTP {0}")]
    Status(u16),
    #[error("CoinGecko sent an unreadable body: {0}")]
    Parse(String),
    #[error("CoinGecko has no price for `{0}`")]
    Missing(String),
}

#[async_trait]
pub trait PriceSource: Send + Sync {
    async fn fetch(&self, coins: &[CoinRef], now: Ms) -> Result<PriceSnapshot, PriceError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyKind {
    /// Free demo key: header `x-cg-demo-api-key`, base `https://api.coingecko.com/api/v3`.
    Demo,
    /// Paid key: header `x-cg-pro-api-key`, base `https://pro-api.coingecko.com/api/v3`.
    Pro,
}

#[derive(Clone, Debug)]
pub struct CoinGeckoConfig {
    pub base_url: String,
    pub api_key: Option<String>,
    pub key_kind: KeyKind,
    pub timeout: Duration,
    /// When true a coin the source has no price for is left out of the snapshot (the API then marks the asset
    /// NO_PRICE_COVERAGE) instead of failing the whole refresh. It is still an error if nothing is priced.
    pub allow_missing: bool,
}

impl CoinGeckoConfig {
    pub fn demo(api_key: Option<String>) -> Self {
        Self { base_url: "https://api.coingecko.com/api/v3".into(), api_key, key_kind: KeyKind::Demo, timeout: Duration::from_secs(5), allow_missing: false }
    }
    pub fn pro(api_key: String) -> Self {
        Self { base_url: "https://pro-api.coingecko.com/api/v3".into(), api_key: Some(api_key), key_kind: KeyKind::Pro, timeout: Duration::from_secs(5), allow_missing: false }
    }
}

pub struct CoinGecko {
    http: reqwest::Client,
    cfg: CoinGeckoConfig,
}

impl CoinGecko {
    pub fn new(cfg: CoinGeckoConfig) -> Result<Self, PriceError> {
        let http = reqwest::Client::builder().timeout(cfg.timeout).user_agent("sama-backend").build().map_err(|e| PriceError::Http(e.to_string()))?;
        Ok(Self { http, cfg })
    }
}

#[derive(Deserialize)]
struct Row {
    usd: Option<serde_json::Number>,
    usd_24h_change: Option<f64>,
}

/// JSON numbers go through their text form so `186.42` stays exactly 186.42 (no binary float in between).
fn number_to_decimal(n: &serde_json::Number) -> Option<Decimal> {
    let text = n.to_string();
    text.parse::<Decimal>().ok().or_else(|| Decimal::from_scientific(&text).ok())
}

#[async_trait]
impl PriceSource for CoinGecko {
    async fn fetch(&self, coins: &[CoinRef], now: Ms) -> Result<PriceSnapshot, PriceError> {
        let url = format!("{}/simple/price", self.cfg.base_url.trim_end_matches('/'));
        // One request per 100 ids keeps the URL short; every chunk must succeed or the whole refresh fails.
        let mut body: HashMap<String, Row> = HashMap::new();
        for chunk in coins.chunks(100) {
            let ids = chunk.iter().map(|c| c.coingecko_id.as_str()).collect::<Vec<_>>().join(",");
            let mut req = self.http.get(&url).query(&[("ids", ids.as_str()), ("vs_currencies", "usd"), ("include_24hr_change", "true")]);
            if let Some(key) = &self.cfg.api_key {
                let header = if self.cfg.key_kind == KeyKind::Pro { "x-cg-pro-api-key" } else { "x-cg-demo-api-key" };
                req = req.header(header, key);
            }
            let res = req.send().await.map_err(|e| PriceError::Http(e.to_string()))?;
            if !res.status().is_success() {
                return Err(PriceError::Status(res.status().as_u16()));
            }
            let part: HashMap<String, Row> = res.json().await.map_err(|e| PriceError::Parse(e.to_string()))?;
            body.extend(part);
        }

        let mut prices = BTreeMap::new();
        for c in coins {
            let usd = body.get(&c.coingecko_id).and_then(|r| r.usd.as_ref()).and_then(number_to_decimal);
            let Some(usd) = usd else {
                if self.cfg.allow_missing { continue; }
                return Err(PriceError::Missing(c.coingecko_id.clone()));
            };
            if usd <= Decimal::ZERO {
                return Err(PriceError::Parse(format!("non-positive price for {}", c.coingecko_id)));
            }
            let change = body.get(&c.coingecko_id).and_then(|r| r.usd_24h_change).unwrap_or(0.0);
            prices.insert(c.symbol.clone(), PriceRow { price: Money(usd), change_24h_pct: change });
        }
        if prices.is_empty() && !coins.is_empty() {
            return Err(PriceError::Missing("every requested coin".into()));
        }
        Ok(PriceSnapshot { id: ulid::Ulid::new().to_string(), fetched_at: now, prices })
    }
}

/// Wall clock in epoch ms. Injected in tests.
pub fn now_ms() -> Ms {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as Ms).unwrap_or(0)
}

/// Latest good snapshot, refreshed in the background. Readers get the snapshot as it is, with its real age.
pub struct PriceCache {
    source: Arc<dyn PriceSource>,
    coins: Vec<CoinRef>,
    latest: RwLock<Option<Arc<PriceSnapshot>>>,
    clock: Arc<dyn Fn() -> Ms + Send + Sync>,
}

impl PriceCache {
    pub fn new(source: Arc<dyn PriceSource>, coins: Vec<CoinRef>) -> Self {
        Self { source, coins, latest: RwLock::new(None), clock: Arc::new(now_ms) }
    }
    pub fn with_clock(mut self, clock: Arc<dyn Fn() -> Ms + Send + Sync>) -> Self {
        self.clock = clock;
        self
    }
    pub fn now(&self) -> Ms {
        (self.clock)()
    }
    pub async fn latest(&self) -> Option<Arc<PriceSnapshot>> {
        self.latest.read().await.clone()
    }
    /// One refresh. On failure the previous snapshot stays, untouched, and keeps aging.
    pub async fn refresh(&self) -> Result<Arc<PriceSnapshot>, PriceError> {
        match self.source.fetch(&self.coins, self.now()).await {
            Ok(s) => {
                let s = Arc::new(s);
                *self.latest.write().await = Some(s.clone());
                Ok(s)
            }
            Err(e) => {
                tracing::warn!(error = %e, "price refresh failed; keeping the previous snapshot");
                Err(e)
            }
        }
    }
    /// Refresh forever every `every`. Spawn it once at startup.
    pub async fn run(self: Arc<Self>, every: Duration) {
        let mut tick = tokio::time::interval(every);
        loop {
            tick.tick().await;
            let _ = self.refresh().await;
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// US market hours, used for the price-guard band (the band is wider when the stock market is closed).

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = if m > 2 { m - 3 } else { m + 9 } as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// 0 = Sunday.
fn weekday(days: i64) -> i64 {
    (days + 4).rem_euclid(7)
}

fn nth_sunday(year: i64, month: u32, n: i64) -> i64 {
    let first = days_from_civil(year, month, 1);
    first + (7 - weekday(first)) % 7 + 7 * (n - 1)
}

/// Regular US session, Monday to Friday 09:30 to 16:00 New York time. Exchange holidays are NOT modelled [U]: on a
/// holiday this says "open", which only makes the guard band the narrower one.
pub fn us_market_open(at: Ms) -> bool {
    let days = at.div_euclid(86_400_000);
    if matches!(weekday(days), 0 | 6) {
        return false;
    }
    let (year, _, _) = civil_from_days(days);
    let dst = days >= nth_sunday(year, 3, 2) && days < nth_sunday(year, 11, 1);
    let (open, close) = if dst { (13 * 60 + 30, 20 * 60) } else { (14 * 60 + 30, 21 * 60) }; // minutes after 00:00 UTC
    let minute = at.rem_euclid(86_400_000) / 60_000;
    (open..close).contains(&minute)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{header, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn coins() -> Vec<CoinRef> {
        vec![CoinRef { symbol: Symbol::new("NVDA"), coingecko_id: "nvidia-xstock".into() }, CoinRef { symbol: Symbol::new("USDC"), coingecko_id: "usd-coin".into() }]
    }

    fn client(server: &MockServer) -> CoinGecko {
        CoinGecko::new(CoinGeckoConfig { base_url: server.uri(), api_key: Some("k".into()), key_kind: KeyKind::Demo, timeout: Duration::from_secs(2), allow_missing: false }).unwrap()
    }

    #[tokio::test]
    async fn parses_prices_exactly_and_sends_the_demo_key() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/simple/price"))
            .and(query_param("ids", "nvidia-xstock,usd-coin"))
            .and(header("x-cg-demo-api-key", "k"))
            .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"nvidia-xstock":{"usd":186.42,"usd_24h_change":1.84},"usd-coin":{"usd":1,"usd_24h_change":0.0}}"#))
            .mount(&server)
            .await;
        let snap = client(&server).fetch(&coins(), 1_000).await.unwrap();
        assert_eq!(snap.price(&Symbol::new("NVDA")).unwrap().0.to_string(), "186.42");
        assert_eq!(snap.fetched_at, 1_000);
        assert!((snap.prices[&Symbol::new("NVDA")].change_24h_pct - 1.84).abs() < 1e-9);
    }

    #[tokio::test]
    async fn a_missing_coin_is_an_error_not_a_default() {
        let server = MockServer::start().await;
        Mock::given(method("GET")).respond_with(ResponseTemplate::new(200).set_body_string(r#"{"usd-coin":{"usd":1}}"#)).mount(&server).await;
        assert!(matches!(client(&server).fetch(&coins(), 0).await, Err(PriceError::Missing(id)) if id == "nvidia-xstock"));
    }

    #[tokio::test]
    async fn tolerant_mode_skips_a_missing_coin_but_never_returns_nothing() {
        let server = MockServer::start().await;
        Mock::given(method("GET")).respond_with(ResponseTemplate::new(200).set_body_string(r#"{"usd-coin":{"usd":1}}"#)).mount(&server).await;
        let c = CoinGecko::new(CoinGeckoConfig { base_url: server.uri(), api_key: None, key_kind: KeyKind::Demo, timeout: Duration::from_secs(2), allow_missing: true }).unwrap();
        let snap = c.fetch(&coins(), 0).await.unwrap();
        assert_eq!(snap.prices.len(), 1);
        let empty = MockServer::start().await;
        Mock::given(method("GET")).respond_with(ResponseTemplate::new(200).set_body_string("{}")).mount(&empty).await;
        let c = CoinGecko::new(CoinGeckoConfig { base_url: empty.uri(), api_key: None, key_kind: KeyKind::Demo, timeout: Duration::from_secs(2), allow_missing: true }).unwrap();
        assert!(matches!(c.fetch(&coins(), 0).await, Err(PriceError::Missing(_))));
    }

    #[tokio::test]
    async fn rate_limit_and_junk_are_reported() {
        let server = MockServer::start().await;
        Mock::given(method("GET")).respond_with(ResponseTemplate::new(429)).mount(&server).await;
        assert!(matches!(client(&server).fetch(&coins(), 0).await, Err(PriceError::Status(429))));
        let junk = MockServer::start().await;
        Mock::given(method("GET")).respond_with(ResponseTemplate::new(200).set_body_string("<html>")).mount(&junk).await;
        assert!(matches!(client(&junk).fetch(&coins(), 0).await, Err(PriceError::Parse(_))));
    }

    #[tokio::test]
    async fn a_zero_price_is_rejected() {
        let server = MockServer::start().await;
        Mock::given(method("GET")).respond_with(ResponseTemplate::new(200).set_body_string(r#"{"nvidia-xstock":{"usd":0},"usd-coin":{"usd":1}}"#)).mount(&server).await;
        assert!(matches!(client(&server).fetch(&coins(), 0).await, Err(PriceError::Parse(_))));
    }

    struct Flaky(std::sync::atomic::AtomicBool);
    #[async_trait]
    impl PriceSource for Flaky {
        async fn fetch(&self, coins: &[CoinRef], now: Ms) -> Result<PriceSnapshot, PriceError> {
            if self.0.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(PriceError::Status(503));
            }
            let prices = coins.iter().map(|c| (c.symbol.clone(), PriceRow { price: Money::from_i64(1), change_24h_pct: 0.0 })).collect();
            Ok(PriceSnapshot { id: "s".into(), fetched_at: now, prices })
        }
    }

    #[tokio::test]
    async fn failed_refresh_keeps_the_old_snapshot_and_its_age() {
        let fail = Arc::new(Flaky(std::sync::atomic::AtomicBool::new(false)));
        let clock = Arc::new(std::sync::atomic::AtomicI64::new(1_000));
        let c2 = clock.clone();
        let cache = PriceCache::new(fail.clone(), coins()).with_clock(Arc::new(move || c2.load(std::sync::atomic::Ordering::SeqCst)));
        cache.refresh().await.unwrap();
        fail.0.store(true, std::sync::atomic::Ordering::SeqCst);
        clock.store(61_000, std::sync::atomic::Ordering::SeqCst);
        assert!(cache.refresh().await.is_err());
        let s = cache.latest().await.unwrap();
        assert_eq!(s.fetched_at, 1_000, "the timestamp must not be refreshed by a failure");
        assert!(s.is_stale(cache.now(), 30_000));
    }

    fn ms(y: i64, m: u32, d: u32, h: i64, min: i64) -> Ms {
        (days_from_civil(y, m, d) * 86_400 + h * 3600 + min * 60) * 1000
    }

    #[test]
    fn market_hours_follow_new_york_time() {
        assert!(us_market_open(ms(2026, 12, 7, 15, 0))); // Monday, EST: 14:30 to 21:00 UTC
        assert!(!us_market_open(ms(2026, 12, 7, 14, 0)));
        assert!(!us_market_open(ms(2026, 12, 7, 21, 0)));
        assert!(!us_market_open(ms(2026, 12, 6, 15, 0))); // Sunday
        assert!(!us_market_open(ms(2026, 12, 5, 15, 0))); // Saturday
        assert!(us_market_open(ms(2026, 7, 1, 13, 45))); // Wednesday, EDT: 13:30 to 20:00 UTC
        assert!(!us_market_open(ms(2026, 7, 1, 13, 0)));
    }

    #[test]
    fn dst_switches_on_the_right_sundays() {
        // 2026: DST starts Sunday 8 March, ends Sunday 1 November.
        assert_eq!(civil_from_days(nth_sunday(2026, 3, 2)), (2026, 3, 8));
        assert_eq!(civil_from_days(nth_sunday(2026, 11, 1)), (2026, 11, 1));
        assert!(us_market_open(ms(2026, 3, 9, 13, 45))); // Monday after the change: EDT
        assert!(!us_market_open(ms(2026, 3, 6, 13, 45))); // Friday before: EST, still closed at 13:45 UTC
    }
}
