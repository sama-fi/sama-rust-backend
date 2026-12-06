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
    let cfg = Config::local(program, auth_pda, secret.into_bytes());

    let defs = assets::placeholder_universe();
    let key = std::env::var("COINGECKO_API_KEY").ok();
    let source = Arc::new(CoinGecko::new(CoinGeckoConfig::demo(key)).map_err(|e| anyhow::anyhow!("{e}"))?);
    let prices = Arc::new(PriceCache::new(source, assets::coin_refs(&defs)));
    if let Err(e) = prices.refresh().await {
        tracing::warn!("first price refresh failed: {e}; /readyz stays red until one succeeds");
    }
    tokio::spawn(prices.clone().run(Duration::from_secs(10)));

    let state = AppState::new(cfg, defs, prices, Arc::new(FakeChain::default()));
    let addr = env_or("SAMA_BIND", "127.0.0.1:8080");
    let listener = tokio::net::TcpListener::bind(&addr).await.with_context(|| format!("bind {addr}"))?;
    tracing::info!("sama-api listening on {addr}");
    axum::serve(listener, app::router(state)).with_graceful_shutdown(async { let _ = tokio::signal::ctrl_c().await; }).await?;
    Ok(())
}
