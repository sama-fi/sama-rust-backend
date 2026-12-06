//! Wire shapes of the P0 endpoints. These are the source of truth: `cargo test -p sama-api` exports them with ts-rs to
//! `crates/sama-api/bindings/`, and `bun run types:export` in `sama-packages` copies them over the hand-written ones.

use sama_types::{Address, Atoms, Money, Ms, Symbol};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct HealthOk {
    pub status: &'static str,
}

#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct Check {
    pub name: String,
    pub ok: bool,
    pub detail: Option<String>,
}

#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct Ready {
    pub ready: bool,
    pub checks: Vec<Check>,
}

// --- config -----------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct BatchConfig {
    #[ts(type = "number")]
    pub duration_ms: u64,
    pub wait_options_minutes: Vec<u32>,
    pub default_wait_minutes: u32,
}
#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct PriceConfig {
    #[ts(type = "number")]
    pub max_age_ms: u64,
    pub guard_bps: u32,
    pub guard_bps_closed_market: u32,
    pub source: String,
}
#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct FeeConfig {
    pub protocol_bps: u32,
    pub network_fee_usd_estimate: Money,
}
#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct LimitsConfig {
    pub max_order_usd: Money,
    pub min_order_usd: Money,
    pub max_ring_len: u32,
}
#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct PausedConfig {
    pub global: bool,
    pub assets: Vec<Symbol>,
}
#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct MaintenanceConfig {
    pub message: String,
    #[ts(type = "number | null")]
    pub until: Option<Ms>,
}
#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct LegalConfig {
    pub region_notice: String,
}

#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct PublicConfig {
    pub cluster: String,
    pub program_id: Address,
    pub auth_pda: Address,
    pub api_version: String,
    #[ts(type = "number")]
    pub server_time: Ms,
    pub batch: BatchConfig,
    pub price: PriceConfig,
    pub fee: FeeConfig,
    pub limits: LimitsConfig,
    pub slippage_options: Vec<String>,
    pub paused: PausedConfig,
    pub maintenance: Option<MaintenanceConfig>,
    pub legal: LegalConfig,
    pub attribution: crate::envelope::Attribution,
}

// --- auth -------------------------------------------------------------------------------------------------------

#[derive(Debug, Deserialize, TS)]
#[ts(export)]
pub struct ChallengeRequest {
    pub address: Address,
    pub domain: String,
}
#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct AuthChallenge {
    pub nonce: String,
    pub message: String,
    #[ts(type = "number")]
    pub issued_at: Ms,
    #[ts(type = "number")]
    pub expires_at: Ms,
}
#[derive(Debug, Deserialize, TS)]
#[ts(export)]
pub struct SessionRequest {
    pub address: Address,
    pub message: String,
    /// Base64 ed25519 signature over the UTF-8 bytes of `message`.
    pub signature: String,
}
#[derive(Debug, Deserialize, TS)]
#[ts(export)]
pub struct RefreshRequest {
    pub refresh_token: String,
}
#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct AuthSession {
    pub access_token: String,
    #[ts(type = "number")]
    pub access_expires_at: Ms,
    pub refresh_token: String,
    #[ts(type = "number")]
    pub refresh_expires_at: Ms,
    pub address: Address,
}
#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct MeFlags {
    pub invited_tester: bool,
    pub region_warning: Option<String>,
}
#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct Me {
    pub address: Address,
    pub short: String,
    #[ts(type = "number")]
    pub created_at: Ms,
    #[ts(type = "number | null")]
    pub first_seen_batch: Option<u64>,
    pub flags: MeFlags,
}

// --- assets and prices ------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum AssetKind {
    Stock,
    Cash,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum TokenProgramName {
    #[serde(rename = "token")]
    Token,
    #[serde(rename = "token-2022")]
    Token2022,
}
#[derive(Clone, Copy, Debug, Serialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[ts(export)]
pub enum ExclusionReason {
    NoPriceCoverage,
    MintHasTransferHook,
    MintPaused,
    ScaledUiUnverified,
    PausedByOperator,
}
#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct Exclusion {
    pub reason: ExclusionReason,
    pub detail: String,
}
#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct Asset {
    pub symbol: Symbol,
    pub label: String,
    pub name: String,
    pub kind: AssetKind,
    pub issuer: String,
    pub mint: Address,
    pub decimals: u8,
    pub token_program: TokenProgramName,
    pub logo_url: Option<String>,
    pub price: Money,
    pub change_24h_pct: f64,
    pub volume_24h_usd: Money,
    pub matched_24h_usd: Money,
    pub tradable: bool,
    pub exclusion: Option<Exclusion>,
}

#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct PriceQuote {
    pub symbol: Symbol,
    pub price: Money,
    pub change_24h_pct: f64,
    pub market_open: bool,
}
#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct OnchainPost {
    #[ts(type = "number | null")]
    pub batch_no: Option<u64>,
    #[ts(type = "number | null")]
    pub posted_at: Option<Ms>,
    pub tx: Option<String>,
}
#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct PriceSnapshotDto {
    pub snapshot_id: String,
    #[ts(type = "number")]
    pub fetched_at: Ms,
    #[ts(type = "number")]
    pub age_ms: i64,
    pub stale: bool,
    pub prices: Vec<PriceQuote>,
    pub onchain: OnchainPost,
}

// --- batches ----------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum BatchState {
    Open,
    Sealed,
    Priced,
    Rejected,
    Settling,
    Settled,
}
#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct BatchBrief {
    #[ts(type = "number")]
    pub batch_no: u64,
    #[ts(type = "number")]
    pub closes_at: Ms,
    pub state: BatchState,
}

// --- quote ------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum SwapMode {
    In,
    Out,
}
#[derive(Debug, Deserialize, TS)]
#[ts(export)]
pub struct QuoteRequest {
    pub from: Symbol,
    pub to: Symbol,
    pub amount: Money,
    pub mode: SwapMode,
    pub slippage: String,
}
#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct QuoteReference {
    pub source: String,
    pub snapshot_id: String,
    pub price_from: Money,
    pub price_to: Money,
    #[ts(type = "number")]
    pub fetched_at: Ms,
    #[ts(type = "number")]
    pub age_ms: i64,
}
#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct QuoteJupiter {
    pub available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub receive: Option<Money>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub price_impact_pct: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub route: Option<String>,
}
#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct QuoteGuard {
    pub band_bps: u32,
    pub market_open: bool,
}
#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct Warning {
    pub code: String,
    pub message: String,
}
#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct Quote {
    pub quote_id: String,
    #[ts(type = "number")]
    pub expires_at: Ms,
    pub from: Symbol,
    pub to: Symbol,
    pub sell: Money,
    pub receive: Money,
    pub min_receive: Money,
    pub slippage_pct: f64,
    pub usd: Money,
    pub rate: Money,
    pub fee_usd: Money,
    pub reference: QuoteReference,
    pub jupiter: QuoteJupiter,
    /// Always null until Gap Monitor has measured samples (PRD: no saving claim without a measurement).
    pub saved_usd: Option<Money>,
    pub saved_label: Option<String>,
    pub batch: BatchBrief,
    pub guard: QuoteGuard,
    pub warnings: Vec<Warning>,
}

// --- orders -----------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SealedDetails {
    pub owner: Address,
    pub sell_mint: Address,
    pub sell_amount: Atoms,
    pub buy_mint: Address,
    pub min_receive: Atoms,
    /// u64 as a string.
    pub nonce: String,
    /// 32 random bytes, base64.
    pub salt: String,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct OrderOptions {
    pub route_remainder: bool,
    pub wait_minutes: u32,
}
#[derive(Debug, Deserialize, TS)]
#[ts(export)]
pub struct PlaceOrderRequest {
    pub order: Address,
    pub place_signature: String,
    #[ts(type = "number")]
    pub batch_no: u64,
    pub sealed: SealedDetails,
    pub options: OrderOptions,
    #[ts(optional)]
    pub quote_id: Option<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum OrderStatus {
    Signed,
    Finding,
    Matching,
    Settling,
    Routed,
    Settled,
    PartiallyMatched,
    Rejected,
    Cancelled,
    Expired,
    Failed,
}
#[derive(Clone, Debug, Serialize, TS)]
#[ts(export)]
pub struct OrderAck {
    pub order_id: Address,
    #[ts(type = "number")]
    pub batch_no: u64,
    pub status: OrderStatus,
    #[ts(type = "number")]
    pub created_at: Ms,
    #[ts(type = "number")]
    pub closes_at: Ms,
    #[ts(type = "number")]
    pub expires_at: Ms,
    pub track_url: String,
}
