//! Shared application state: config, price cache, chain reader, auth store and the registered orders.

use crate::assets::AssetDef;
use crate::auth::AuthStore;
use crate::chain::Chain;
use crate::dto::OrderStatus;
use sama_coingecko::PriceCache;
use sama_jupiter::QuoteSource;
use sama_types::{Address, Ms};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug)]
pub struct Config {
    pub cluster: String,
    pub program_id: Address,
    pub auth_pda: Address,
    pub jwt_secret: Vec<u8>,
    pub allowed_domains: Vec<String>,
    pub batch_duration_ms: u64,
    pub price_max_age_ms: u64,
    pub guard_bps: u32,
    pub guard_bps_closed_market: u32,
    pub protocol_bps: u32,
    pub max_order_usd: u32,
    pub min_order_usd: u32,
}

impl Config {
    /// Defaults from PRD section 8; the `[U]` values (batch length, guard bands, limits) are not decided yet.
    pub fn local(program_id: Address, auth_pda: Address, jwt_secret: Vec<u8>) -> Self {
        Self {
            cluster: "devnet".into(),
            program_id,
            auth_pda,
            jwt_secret,
            allowed_domains: vec!["localhost".into(), "app.sama.fi".into()],
            batch_duration_ms: 60_000,
            price_max_age_ms: 30_000,
            guard_bps: 50,
            guard_bps_closed_market: 150,
            protocol_bps: 0,
            max_order_usd: 10_000,
            min_order_usd: 1,
        }
    }
}

#[derive(Clone, Debug)]
pub struct StoredOrder {
    pub owner: Address,
    pub batch_no: u64,
    pub status: OrderStatus,
    pub created_at: Ms,
}

pub struct AppState {
    pub cfg: Config,
    pub assets: Vec<AssetDef>,
    pub prices: Arc<PriceCache>,
    pub chain: Arc<dyn Chain>,
    pub jupiter: Option<Arc<dyn QuoteSource>>,
    pub auth: AuthStore,
    pub orders: Mutex<HashMap<Address, StoredOrder>>,
}

impl AppState {
    pub fn new(cfg: Config, assets: Vec<AssetDef>, prices: Arc<PriceCache>, chain: Arc<dyn Chain>) -> Arc<Self> {
        Arc::new(Self { cfg, assets, prices, chain, jupiter: None, auth: AuthStore::default(), orders: Mutex::new(HashMap::new()) })
    }

    pub fn now(&self) -> Ms {
        self.prices.now()
    }

    /// Placeholder clock until the indexer reports real batches: one batch every `batch_duration_ms` since the epoch.
    pub fn current_batch(&self, now: Ms) -> (u64, Ms) {
        let d = self.cfg.batch_duration_ms.max(1) as i64;
        let no = (now / d) as u64;
        (no, (no as i64 + 1) * d)
    }
}
