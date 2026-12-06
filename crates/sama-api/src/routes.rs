//! Handlers for the P0 endpoints of API-CONTRACT-SAMA.md. Each returns the `{ data, meta }` envelope.

use crate::auth::AuthUser;
use crate::chain::commitment;
use crate::dto::*;
use crate::envelope::{ApiResult, Attribution, Reply};
use crate::error::{ApiError, ErrorCode};
use crate::state::{AppState, StoredOrder};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use base64::Engine;
use rust_decimal::prelude::*;
use rust_decimal::RoundingStrategy;
use sama_coingecko::us_market_open;
use sama_types::{Money, Symbol};
use std::sync::Arc;

type S = State<Arc<AppState>>;

// --- system -----------------------------------------------------------------------------------------------------

pub async fn health() -> Json<HealthOk> {
    Json(HealthOk { status: "ok" })
}

pub async fn ready(State(st): S) -> (StatusCode, Json<Ready>) {
    let now = st.now();
    let chain_ok = st.chain.healthy().await;
    let snap = st.prices.latest().await;
    let price_ok = snap.as_ref().map(|s| !s.is_stale(now, st.cfg.price_max_age_ms as i64)).unwrap_or(false);
    let checks = vec![
        Check { name: "chain".into(), ok: chain_ok, detail: None },
        Check { name: "prices".into(), ok: price_ok, detail: snap.map(|s| format!("age {} ms", s.age_ms(now))) },
    ];
    let ready = checks.iter().all(|c| c.ok);
    (if ready { StatusCode::OK } else { StatusCode::SERVICE_UNAVAILABLE }, Json(Ready { ready, checks }))
}

pub async fn config(State(st): S) -> ApiResult<PublicConfig> {
    let now = st.now();
    let c = &st.cfg;
    Reply::new("computed", now).ok(PublicConfig {
        cluster: c.cluster.clone(),
        program_id: c.program_id.clone(),
        auth_pda: c.auth_pda.clone(),
        api_version: env!("CARGO_PKG_VERSION").into(),
        server_time: now,
        batch: BatchConfig { duration_ms: c.batch_duration_ms, wait_options_minutes: vec![1, 3, 5], default_wait_minutes: 5 },
        price: PriceConfig { max_age_ms: c.price_max_age_ms, guard_bps: c.guard_bps, guard_bps_closed_market: c.guard_bps_closed_market, source: "coingecko".into() },
        fee: FeeConfig { protocol_bps: c.protocol_bps, network_fee_usd_estimate: Money::ZERO },
        limits: LimitsConfig { max_order_usd: Money::from_i64(c.max_order_usd as i64), min_order_usd: Money::from_i64(c.min_order_usd as i64), max_ring_len: 4 },
        slippage_options: vec!["0.1".into(), "0.5".into(), "1.0".into(), "auto".into()],
        paused: PausedConfig { global: false, assets: vec![] },
        maintenance: None,
        legal: LegalConfig { region_notice: "Not available to residents of restricted regions.".into() },
        attribution: Attribution::coingecko(),
    })
}

// --- auth -------------------------------------------------------------------------------------------------------

pub async fn auth_challenge(State(st): S, Json(req): Json<ChallengeRequest>) -> ApiResult<AuthChallenge> {
    let now = st.now();
    let ch = st.auth.challenge(&st.cfg, &req.address, &req.domain, now)?;
    Reply::new("computed", now).ok(ch)
}

pub async fn auth_session(State(st): S, Json(req): Json<SessionRequest>) -> ApiResult<AuthSession> {
    let now = st.now();
    let s = st.auth.open_session(&st.cfg, &req.address, &req.message, &req.signature, now)?;
    Reply::new("computed", now).ok(s)
}

pub async fn auth_refresh(State(st): S, Json(req): Json<RefreshRequest>) -> ApiResult<AuthSession> {
    let now = st.now();
    let s = st.auth.rotate(&st.cfg, &req.refresh_token, now)?;
    Reply::new("computed", now).ok(s)
}

pub async fn auth_logout(State(st): S, Json(req): Json<RefreshRequest>) -> StatusCode {
    st.auth.logout(&req.refresh_token);
    StatusCode::NO_CONTENT
}

pub async fn me(State(st): S, AuthUser(addr): AuthUser) -> ApiResult<Me> {
    let now = st.now();
    // `created_at` needs the users table; until then the first request of the session stands in for it.
    Reply::new("computed", now).ok(Me { short: addr.short(), address: addr, created_at: now, first_seen_batch: None, flags: MeFlags { invited_tester: false, region_warning: None } })
}

// --- assets and prices ------------------------------------------------------------------------------------------

async fn fresh_prices(st: &AppState) -> Result<(Arc<sama_coingecko::PriceSnapshot>, i64), ApiError> {
    let now = st.now();
    let snap = st.prices.latest().await.ok_or_else(|| ApiError::new(ErrorCode::UpstreamUnavailable, "Prices are not available yet.").retry_after(2000))?;
    let age = snap.age_ms(now);
    if snap.is_stale(now, st.cfg.price_max_age_ms as i64) {
        return Err(ApiError::new(ErrorCode::PriceStale, "Prices are too old to quote right now.").with_details(serde_json::json!({ "age_ms": age, "max_age_ms": st.cfg.price_max_age_ms })).retry_after(2000));
    }
    Ok((snap, age))
}

pub async fn assets(State(st): S) -> ApiResult<Vec<Asset>> {
    let now = st.now();
    let snap = st.prices.latest().await;
    let rows = st
        .assets
        .iter()
        .map(|d| {
            let row = snap.as_ref().and_then(|s| s.prices.get(&d.symbol));
            let tradable = row.is_some();
            Asset {
                symbol: d.symbol.clone(),
                label: d.label.clone(),
                name: d.name.clone(),
                kind: d.kind,
                issuer: d.issuer.clone(),
                mint: d.mint.clone(),
                decimals: d.decimals,
                token_program: d.token_program,
                logo_url: None,
                price: row.map(|r| r.price).unwrap_or(Money::ZERO),
                change_24h_pct: row.map(|r| r.change_24h_pct).unwrap_or(0.0),
                // Volumes come from the indexer; zero until it exists, never an invented number.
                volume_24h_usd: Money::ZERO,
                matched_24h_usd: Money::ZERO,
                tradable,
                exclusion: if tradable { None } else { Some(Exclusion { reason: ExclusionReason::NoPriceCoverage, detail: "No current price from the price source.".into() }) },
            }
        })
        .collect();
    Reply::new("coingecko", now).coingecko().ok(rows)
}

pub async fn prices(State(st): S) -> ApiResult<PriceSnapshotDto> {
    let now = st.now();
    let snap = st.prices.latest().await.ok_or_else(|| ApiError::new(ErrorCode::UpstreamUnavailable, "Prices are not available yet.").retry_after(2000))?;
    let open = us_market_open(now);
    let age = snap.age_ms(now);
    let prices = snap.prices.iter().map(|(s, r)| PriceQuote { symbol: s.clone(), price: r.price, change_24h_pct: r.change_24h_pct, market_open: open || s.is_cash() }).collect();
    Reply::new("coingecko", now).coingecko().ok(PriceSnapshotDto {
        snapshot_id: snap.id.clone(),
        fetched_at: snap.fetched_at,
        age_ms: age,
        stale: snap.is_stale(now, st.cfg.price_max_age_ms as i64),
        prices,
        onchain: OnchainPost { batch_no: None, posted_at: None, tx: None },
    })
}

pub async fn batch_current(State(st): S) -> ApiResult<BatchBrief> {
    let now = st.now();
    let (batch_no, closes_at) = st.current_batch(now);
    Reply::new("computed", now).ok(BatchBrief { batch_no, closes_at, state: BatchState::Open })
}

// --- quote ------------------------------------------------------------------------------------------------------

fn floor_to(d: Decimal, dp: u8) -> Decimal {
    d.round_dp_with_strategy(dp as u32, RoundingStrategy::ToZero)
}

pub async fn quote(State(st): S, Json(req): Json<QuoteRequest>) -> ApiResult<Quote> {
    let now = st.now();
    if req.from == req.to {
        return Err(ApiError::validation(vec![("to", "Pick a different token to receive.")]));
    }
    if req.amount.0 <= Decimal::ZERO {
        return Err(ApiError::validation(vec![("amount", "Enter an amount above zero.")]));
    }
    let slippage_pct = match req.slippage.as_str() {
        "0.1" => 0.1,
        "0.5" | "auto" => 0.5,
        "1.0" => 1.0,
        _ => return Err(ApiError::validation(vec![("slippage", "Use 0.1, 0.5, 1.0 or auto.")])),
    };
    let find = |s: &Symbol| st.assets.iter().find(|d| &d.symbol == s).ok_or_else(|| ApiError::new(ErrorCode::AssetNotFound, format!("{s} is not a SAMA asset.")));
    let (from, to) = (find(&req.from)?, find(&req.to)?);
    let (snap, age) = fresh_prices(&st).await?;
    let price = |s: &Symbol| snap.price(s).map(|m| m.0).ok_or_else(|| ApiError::new(ErrorCode::AssetNotTradable, format!("{s} has no current price.")));
    let (pf, pt) = (price(&from.symbol)?, price(&to.symbol)?);

    let (sell, receive) = match req.mode {
        SwapMode::In => (req.amount.0, floor_to(req.amount.0 * pf / pt, to.decimals)),
        SwapMode::Out => (floor_to(req.amount.0 * pt / pf, from.decimals), req.amount.0),
    };
    let usd = sell * pf;
    let slip = Decimal::from_f64(1.0 - slippage_pct / 100.0).ok_or_else(|| ApiError::internal(anyhow::anyhow!("slippage")))?;
    let min_receive = floor_to(receive * slip, to.decimals);
    let (min_usd, max_usd) = (Decimal::from(st.cfg.min_order_usd), Decimal::from(st.cfg.max_order_usd));
    if usd < min_usd {
        return Err(ApiError::new(ErrorCode::OrderTooSmall, format!("The minimum order is ${min_usd}.")));
    }
    if usd > max_usd {
        return Err(ApiError::new(ErrorCode::OrderTooLarge, format!("The maximum order is ${max_usd}.")));
    }
    let (batch_no, closes_at) = st.current_batch(now);
    let open = us_market_open(now);
    let band_bps = if open { st.cfg.guard_bps } else { st.cfg.guard_bps_closed_market };
    let fee_usd = usd * Decimal::from(st.cfg.protocol_bps) / Decimal::from(10_000);
    let mut warnings = vec![];
    if !open && !(from.kind == AssetKind::Cash && to.kind == AssetKind::Cash) {
        warnings.push(Warning { code: "MARKET_CLOSED".into(), message: "US markets are closed, so prices can move at the open.".into() });
    }
    Reply::new("coingecko", now).coingecko().ok(Quote {
        quote_id: format!("q_{}", crate::auth::random_hex(8)),
        expires_at: now + 15_000,
        from: req.from,
        to: req.to,
        sell: Money(sell.normalize()),
        receive: Money(receive.normalize()),
        min_receive: Money(min_receive.normalize()),
        slippage_pct,
        usd: Money(usd.round_dp(2)),
        rate: Money((pf / pt).round_dp(8).normalize()),
        fee_usd: Money(fee_usd.round_dp(2)),
        reference: QuoteReference { source: "coingecko".into(), snapshot_id: snap.id.clone(), price_from: Money(pf), price_to: Money(pt), fetched_at: snap.fetched_at, age_ms: age },
        // Jupiter comparison is not wired into the API yet; saying "unavailable" is the honest default.
        jupiter: QuoteJupiter { available: false, receive: None, price_impact_pct: None, route: None },
        saved_usd: None,
        saved_label: None,
        batch: BatchBrief { batch_no, closes_at, state: BatchState::Open },
        guard: QuoteGuard { band_bps, market_open: open },
        warnings,
    })
}

// --- orders -----------------------------------------------------------------------------------------------------

pub async fn place_order(State(st): S, AuthUser(user): AuthUser, Json(req): Json<PlaceOrderRequest>) -> ApiResult<OrderAck> {
    let now = st.now();
    let s = &req.sealed;
    if s.owner != user {
        return Err(ApiError::forbidden());
    }
    let mut bad: Vec<(&str, &str)> = vec![];
    let nonce = s.nonce.parse::<u64>().ok();
    if nonce.is_none() {
        bad.push(("sealed.nonce", "Must be an unsigned 64-bit integer."));
    }
    let salt: Option<[u8; 32]> = base64::engine::general_purpose::STANDARD.decode(&s.salt).ok().and_then(|v| v.try_into().ok());
    if salt.is_none() {
        bad.push(("sealed.salt", "Must be 32 bytes, base64."));
    }
    if s.sell_amount.0 == 0 {
        bad.push(("sealed.sell_amount", "Must be above zero."));
    }
    if s.min_receive.0 == 0 {
        bad.push(("sealed.min_receive", "Must be above zero."));
    }
    if ![1u32, 3, 5].contains(&req.options.wait_minutes) {
        bad.push(("options.wait_minutes", "Use 1, 3 or 5."));
    }
    if s.sell_mint == s.buy_mint {
        bad.push(("sealed.buy_mint", "Pick a different token to receive."));
    }
    let sell_asset = st.assets.iter().find(|d| d.mint == s.sell_mint);
    if sell_asset.is_none() {
        bad.push(("sealed.sell_mint", "Not a SAMA asset."));
    }
    if !st.assets.iter().any(|d| d.mint == s.buy_mint) {
        bad.push(("sealed.buy_mint", "Not a SAMA asset."));
    }
    let (Some(nonce), Some(salt), Some(sell_asset)) = (nonce, salt, sell_asset) else {
        return Err(ApiError::validation(bad));
    };
    if !bad.is_empty() {
        return Err(ApiError::validation(bad));
    }

    let (current, _) = st.current_batch(now);
    if req.batch_no < current {
        return Err(ApiError::new(ErrorCode::BatchNotOpen, "That batch already closed.").with_details(serde_json::json!({ "current_batch": current })));
    }

    // Size check against the reference price, so a sealed order cannot dodge the limits.
    let (snap, _) = fresh_prices(&st).await?;
    let price = snap.price(&sell_asset.symbol).map(|m| m.0).ok_or_else(|| ApiError::new(ErrorCode::AssetNotTradable, "No current price for this token."))?;
    let usd = Decimal::from(s.sell_amount.0) / Decimal::from(10u64.pow(sell_asset.decimals as u32)) * price;
    if usd < Decimal::from(st.cfg.min_order_usd) {
        return Err(ApiError::new(ErrorCode::OrderTooSmall, "This order is below the minimum."));
    }
    if usd > Decimal::from(st.cfg.max_order_usd) {
        return Err(ApiError::new(ErrorCode::OrderTooLarge, "This order is above the maximum."));
    }

    if st.orders.lock().map_err(|_| ApiError::internal(anyhow::anyhow!("orders lock")))?.contains_key(&req.order) {
        return Err(ApiError::new(ErrorCode::OrderAlreadyRegistered, "This order is already registered."));
    }

    // The chain is the authority: the sealed details must hash to what the program stored.
    let on_chain = st.chain.order(&req.order).await.map_err(ApiError::internal)?;
    let Some(on_chain) = on_chain else {
        return Err(ApiError::new(ErrorCode::OrderNotOnChain, "Your transaction is not confirmed yet. Try again in a moment.").retry_after(1500));
    };
    let expected = commitment(&s.owner, nonce, &s.buy_mint, s.min_receive, &salt);
    let matches = on_chain.commitment == expected && on_chain.owner == s.owner && on_chain.batch_no == req.batch_no && on_chain.sell_mint == s.sell_mint && on_chain.sell_amount == s.sell_amount;
    if !matches {
        return Err(ApiError::new(ErrorCode::CommitmentMismatch, "The order details do not match what was signed."));
    }

    let created_at = now;
    st.orders.lock().map_err(|_| ApiError::internal(anyhow::anyhow!("orders lock")))?.insert(req.order.clone(), StoredOrder { owner: user, batch_no: req.batch_no, status: OrderStatus::Signed, created_at });
    let d = st.cfg.batch_duration_ms as i64;
    Reply::new("chain", now).ok(OrderAck {
        track_url: format!("/orders/{}", req.order),
        order_id: req.order,
        batch_no: req.batch_no,
        status: OrderStatus::Signed,
        created_at,
        closes_at: (req.batch_no as i64 + 1) * d,
        expires_at: on_chain.expires_at,
    })
}

pub async fn not_found_order(Path(id): Path<String>) -> ApiError {
    ApiError::new(ErrorCode::OrderNotFound, format!("No order {id}."))
}
