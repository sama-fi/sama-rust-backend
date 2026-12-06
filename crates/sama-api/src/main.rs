//! `sama-api` binary. Reads its settings from the environment (see README), refreshes prices in the background and
//! serves the router. Until the indexer exists the chain reader is the fake one: orders can only be registered in tests.

use anyhow::Context;
use sama_api::{app, assets, chain::FakeChain, state::{AppState, Config}};
use sama_coingecko::{CoinGecko, CoinGeckoConfig, PriceCache};
use sama_types::Address;
use std::sync::Arc;
use std::time::Duration;

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| default.to_owned())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into())).init();

    let secret = std::env::var("SAMA_JWT_SECRET").context("SAMA_JWT_SECRET is required (32+ random bytes)")?;
    anyhow::ensure!(secret.len() >= 32, "SAMA_JWT_SECRET must be at least 32 characters");
    let program = Address::parse(&env_or("SAMA_PROGRAM_ID", "11111111111111111111111111111111")).context("SAMA_PROGRAM_ID")?;
    let auth_pda = Address::parse(&env_or("SAMA_AUTH_PDA", "11111111111111111111111111111111")).context("SAMA_AUTH_PDA")?;
    let mut cfg = Config::local(program, auth_pda, secret.into_bytes());
    // Sign-In With Solana only issues a challenge for these hosts (the browser's `location.host`, port included).
    if let Ok(list) = std::env::var("SAMA_ALLOWED_DOMAINS") {
        let hosts: Vec<String> = list.split(',').map(|h| h.trim().to_owned()).filter(|h| !h.is_empty()).collect();
        anyhow::ensure!(!hosts.is_empty(), "SAMA_ALLOWED_DOMAINS is set but empty");
        cfg.allowed_domains = hosts;
    }

    let defs = match std::env::var("SAMA_ASSETS_FILE") {
        Ok(path) => assets::from_json(&std::fs::read_to_string(&path).with_context(|| format!("read {path}"))?).map_err(|e| anyhow::anyhow!(e))?,
        Err(_) => {
            tracing::warn!("SAMA_ASSETS_FILE not set: serving PLACEHOLDER assets (fake mints)");
            assets::placeholder_universe()
        }
    };
    tracing::info!("asset universe: {} assets", defs.len());
    let key = std::env::var("COINGECKO_API_KEY").ok();
    let source = Arc::new(CoinGecko::new({ let mut c = match std::env::var("COINGECKO_PRO_KEY") { Ok(k) => CoinGeckoConfig::pro(k), Err(_) => CoinGeckoConfig::demo(key) }; c.allow_missing = std::env::var("SAMA_ALLOW_MISSING_PRICES").map(|v| v == "1").unwrap_or(false); c }).map_err(|e| anyhow::anyhow!("{e}"))?);
    let prices = Arc::new(PriceCache::new(source, assets::coin_refs(&defs)));
    if let Err(e) = prices.refresh().await {
        tracing::warn!("first price refresh failed: {e}; /readyz stays red until one succeeds");
    }
    tokio::spawn(prices.clone().run(Duration::from_secs(std::env::var("SAMA_PRICE_REFRESH_S").ok().and_then(|v| v.parse().ok()).unwrap_or(30))));

    let state = AppState::new(cfg, defs, prices, Arc::new(FakeChain::default()));
    let addr = env_or("SAMA_BIND", "127.0.0.1:8080");
    let listener = tokio::net::TcpListener::bind(&addr).await.with_context(|| format!("bind {addr}"))?;
    tracing::info!("sama-api listening on {addr}");
    axum::serve(listener, app::router(state)).with_graceful_shutdown(async { let _ = tokio::signal::ctrl_c().await; }).await?;
    Ok(())
}
