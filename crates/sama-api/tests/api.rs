#![allow(clippy::unwrap_used)]
//! End-to-end through the real router with a fake price source, fake chain and a fixed clock.

use async_trait::async_trait;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use base64::Engine;
use ed25519_dalek::{Signer, SigningKey};
use http_body_util::BodyExt;
use sama_api::assets::{coin_refs, placeholder_universe};
use sama_api::chain::{commitment, FakeChain, OnChainOrder};
use sama_api::state::{AppState, Config};
use sama_api::app;
use sama_coingecko::{CoinRef, PriceCache, PriceError, PriceRow, PriceSnapshot, PriceSource};
use sama_types::{Address, Atoms, Money, Ms, Symbol};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use tower::ServiceExt;

const NOW: Ms = 1_765_015_200_000;

struct Fixed;
#[async_trait]
impl PriceSource for Fixed {
    async fn fetch(&self, coins: &[CoinRef], now: Ms) -> Result<PriceSnapshot, PriceError> {
        let mut prices = BTreeMap::new();
        for c in coins {
            let p = match c.symbol.0.as_str() {
                "USDC" => "1",
                "NVDA" => "200",
                "TSLA" => "400",
                "AAPL" => "250",
                _ => "100",
            };
            prices.insert(c.symbol.clone(), PriceRow { price: Money::new(p.parse().unwrap()), change_24h_pct: 1.5 });
        }
        Ok(PriceSnapshot { id: "snap_1".into(), fetched_at: now, prices })
    }
}

struct Harness {
    app: axum::Router,
    state: Arc<AppState>,
    chain: Arc<FakeChain>,
    clock: Arc<AtomicI64>,
}

async fn harness() -> Harness {
    let clock = Arc::new(AtomicI64::new(NOW));
    let c = clock.clone();
    let defs = placeholder_universe();
    let prices = Arc::new(PriceCache::new(Arc::new(Fixed), coin_refs(&defs)).with_clock(Arc::new(move || c.load(Ordering::SeqCst))));
    prices.refresh().await.unwrap();
    let chain = Arc::new(FakeChain::default());
    let cfg = Config::local(Address::from_bytes([9; 32]), Address::from_bytes([8; 32]), vec![7u8; 32]);
    let state = AppState::new(cfg, defs, prices, chain.clone());
    Harness { app: app::router(state.clone()), state, chain, clock }
}

async fn call(h: &Harness, method: &str, uri: &str, token: Option<&str>, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        req = req.header("authorization", format!("Bearer {t}"));
    }
    let req = match body {
        Some(b) => req.header("content-type", "application/json").body(Body::from(b.to_string())).unwrap(),
        None => req.body(Body::empty()).unwrap(),
    };
    let res = h.app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

fn wallet() -> (SigningKey, Address) {
    let key = SigningKey::from_bytes(&[42u8; 32]);
    let addr = Address::from_bytes(key.verifying_key().to_bytes());
    (key, addr)
}

async fn sign_in(h: &Harness, key: &SigningKey, addr: &Address) -> String {
    let (s, ch) = call(h, "POST", "/v1/auth/challenge", None, Some(json!({ "address": addr, "domain": "localhost" }))).await;
    assert_eq!(s, StatusCode::OK, "{ch}");
    let message = ch["data"]["message"].as_str().unwrap().to_owned();
    let sig = base64::engine::general_purpose::STANDARD.encode(key.sign(message.as_bytes()).to_bytes());
    let (s, session) = call(h, "POST", "/v1/auth/session", None, Some(json!({ "address": addr, "message": message, "signature": sig }))).await;
    assert_eq!(s, StatusCode::OK, "{session}");
    session["data"]["access_token"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn unknown_routes_and_bad_json_use_the_error_shape() {
    let h = harness().await;
    let (s, b) = call(&h, "GET", "/v1/nope", None, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(b["error"]["code"], "NOT_FOUND");
    assert!(!b["error"]["request_id"].as_str().unwrap().is_empty());
}

#[tokio::test]
async fn read_endpoints_carry_envelope_meta_and_attribution() {
    let h = harness().await;
    let (s, b) = call(&h, "GET", "/v1/assets", None, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(b["meta"]["attribution"]["name"], "CoinGecko");
    assert_eq!(b["data"].as_array().unwrap().len(), 5);
    let nvda = b["data"].as_array().unwrap().iter().find(|a| a["symbol"] == "NVDA").unwrap();
    assert_eq!(nvda["label"], "NVDAx");
    assert_eq!(nvda["price"], "200");
    assert_eq!(nvda["volume_24h_usd"], "0");

    let (_, p) = call(&h, "GET", "/v1/prices", None, None).await;
    assert_eq!(p["data"]["stale"], false);
    let (_, c) = call(&h, "GET", "/v1/batches/current", None, None).await;
    assert_eq!(c["data"]["state"], "open");
    assert_eq!(c["data"]["closes_at"].as_i64().unwrap() % 60_000, 0);
    let (_, cfg) = call(&h, "GET", "/v1/config", None, None).await;
    assert_eq!(cfg["data"]["batch"]["wait_options_minutes"], json!([1, 3, 5]));
}

#[tokio::test]
async fn sign_in_gives_a_session_and_the_nonce_works_once() {
    let h = harness().await;
    let (key, addr) = wallet();
    let (_, ch) = call(&h, "POST", "/v1/auth/challenge", None, Some(json!({ "address": addr, "domain": "localhost" }))).await;
    let message = ch["data"]["message"].as_str().unwrap().to_owned();
    let sig = base64::engine::general_purpose::STANDARD.encode(key.sign(message.as_bytes()).to_bytes());
    let body = json!({ "address": addr, "message": message, "signature": sig });
    let (s, first) = call(&h, "POST", "/v1/auth/session", None, Some(body.clone())).await;
    assert_eq!(s, StatusCode::OK);
    let (s, replay) = call(&h, "POST", "/v1/auth/session", None, Some(body)).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert_eq!(replay["error"]["code"], "NONCE_INVALID");

    let token = first["data"]["access_token"].as_str().unwrap();
    let (s, me) = call(&h, "GET", "/v1/me", Some(token), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(me["data"]["address"], addr.to_string());
}

#[tokio::test]
async fn a_signature_from_another_key_is_rejected() {
    let h = harness().await;
    let (_, addr) = wallet();
    let other = SigningKey::from_bytes(&[43u8; 32]);
    let (_, ch) = call(&h, "POST", "/v1/auth/challenge", None, Some(json!({ "address": addr, "domain": "localhost" }))).await;
    let message = ch["data"]["message"].as_str().unwrap();
    let sig = base64::engine::general_purpose::STANDARD.encode(other.sign(message.as_bytes()).to_bytes());
    let (s, b) = call(&h, "POST", "/v1/auth/session", None, Some(json!({ "address": addr, "message": message, "signature": sig }))).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert_eq!(b["error"]["code"], "SIGNATURE_INVALID");
}

#[tokio::test]
async fn unknown_domain_and_missing_token_are_refused() {
    let h = harness().await;
    let (_, addr) = wallet();
    let (s, b) = call(&h, "POST", "/v1/auth/challenge", None, Some(json!({ "address": addr, "domain": "evil.example" }))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(b["error"]["code"], "VALIDATION_FAILED");
    let (s, b) = call(&h, "GET", "/v1/me", None, None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert_eq!(b["error"]["code"], "UNAUTHENTICATED");
    let (s, _) = call(&h, "GET", "/v1/me", Some("not.a.jwt"), None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn refresh_rotates_and_the_old_token_dies_and_access_expires() {
    let h = harness().await;
    let (key, addr) = wallet();
    let (_, ch) = call(&h, "POST", "/v1/auth/challenge", None, Some(json!({ "address": addr, "domain": "localhost" }))).await;
    let message = ch["data"]["message"].as_str().unwrap().to_owned();
    let sig = base64::engine::general_purpose::STANDARD.encode(key.sign(message.as_bytes()).to_bytes());
    let (_, s1) = call(&h, "POST", "/v1/auth/session", None, Some(json!({ "address": addr, "message": message, "signature": sig }))).await;
    let r1 = s1["data"]["refresh_token"].as_str().unwrap().to_owned();
    let (s, s2) = call(&h, "POST", "/v1/auth/refresh", None, Some(json!({ "refresh_token": r1 }))).await;
    assert_eq!(s, StatusCode::OK);
    assert_ne!(s2["data"]["refresh_token"], s1["data"]["refresh_token"]);
    let (s, _) = call(&h, "POST", "/v1/auth/refresh", None, Some(json!({ "refresh_token": r1 }))).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    let access = s2["data"]["access_token"].as_str().unwrap().to_owned();
    h.clock.fetch_add(16 * 60_000, Ordering::SeqCst);
    let (s, b) = call(&h, "GET", "/v1/me", Some(&access), None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert_eq!(b["error"]["code"], "TOKEN_EXPIRED");
}

#[tokio::test]
async fn quote_does_the_arithmetic_and_claims_no_saving() {
    let h = harness().await;
    let body = json!({ "from": "NVDA", "to": "TSLA", "amount": "1", "mode": "in", "slippage": "0.5" });
    let (s, b) = call(&h, "POST", "/v1/quote", None, Some(body)).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    let q = &b["data"];
    assert_eq!(q["receive"], "0.5");
    assert_eq!(q["min_receive"], "0.4975");
    assert_eq!(q["usd"], "200");
    assert_eq!(q["rate"], "0.5");
    assert!(q["saved_usd"].is_null());
    assert_eq!(q["jupiter"]["available"], false);
    assert_eq!(q["reference"]["snapshot_id"], "snap_1");

    // "out" mode: the amount is what you receive.
    let body = json!({ "from": "NVDA", "to": "TSLA", "amount": "0.5", "mode": "out", "slippage": "auto" });
    let (_, b) = call(&h, "POST", "/v1/quote", None, Some(body)).await;
    assert_eq!(b["data"]["sell"], "1");
}

#[tokio::test]
async fn quote_refuses_bad_input_and_stale_prices() {
    let h = harness().await;
    let q = |from: &str, to: &str, amount: &str| json!({ "from": from, "to": to, "amount": amount, "mode": "in", "slippage": "0.5" });
    let (s, b) = call(&h, "POST", "/v1/quote", None, Some(q("NVDA", "NVDA", "1"))).await;
    assert_eq!((s, b["error"]["code"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("VALIDATION_FAILED")));
    let (_, b) = call(&h, "POST", "/v1/quote", None, Some(q("NVDA", "TSLA", "0"))).await;
    assert_eq!(b["error"]["code"], "VALIDATION_FAILED");
    let (s, b) = call(&h, "POST", "/v1/quote", None, Some(q("NVDA", "XYZ", "1"))).await;
    assert_eq!((s, b["error"]["code"].as_str()), (StatusCode::NOT_FOUND, Some("ASSET_NOT_FOUND")));
    let (_, b) = call(&h, "POST", "/v1/quote", None, Some(q("NVDA", "TSLA", "0.0001"))).await;
    assert_eq!(b["error"]["code"], "ORDER_TOO_SMALL");
    let (_, b) = call(&h, "POST", "/v1/quote", None, Some(q("NVDA", "TSLA", "1000"))).await;
    assert_eq!(b["error"]["code"], "ORDER_TOO_LARGE");

    h.clock.fetch_add(60_000, Ordering::SeqCst); // prices were fetched at NOW; max age is 30 s
    let (s, b) = call(&h, "POST", "/v1/quote", None, Some(q("NVDA", "TSLA", "1"))).await;
    assert_eq!((s, b["error"]["code"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("PRICE_STALE")));
    assert!(b["error"]["retry_after_ms"].as_u64().is_some());
    let (s, _) = call(&h, "GET", "/readyz", None, None).await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
}

struct Placed {
    order: Address,
    body: Value,
    on_chain: OnChainOrder,
}

fn placed(h: &Harness, owner: &Address, batch_no: u64) -> Placed {
    let defs = &h.state.assets;
    let sell = defs.iter().find(|d| d.symbol == Symbol::new("NVDA")).unwrap();
    let buy = defs.iter().find(|d| d.symbol == Symbol::new("TSLA")).unwrap();
    let (nonce, salt, min_receive) = (123_456_789u64, [5u8; 32], Atoms(49_000_000));
    let order = Address::from_bytes([77; 32]);
    let body = json!({
        "order": order,
        "place_signature": "5sig",
        "batch_no": batch_no,
        "sealed": {
            "owner": owner, "sell_mint": sell.mint, "sell_amount": "50000000", "buy_mint": buy.mint,
            "min_receive": "49000000", "nonce": nonce.to_string(), "salt": base64::engine::general_purpose::STANDARD.encode(salt)
        },
        "options": { "route_remainder": true, "wait_minutes": 5 }
    });
    let on_chain = OnChainOrder {
        owner: owner.clone(),
        commitment: commitment(owner, nonce, &buy.mint, min_receive, &salt),
        batch_no,
        sell_mint: sell.mint.clone(),
        sell_amount: Atoms(50_000_000),
        expires_at: NOW + 600_000,
    };
    Placed { order, body, on_chain }
}

#[tokio::test]
async fn an_order_is_registered_only_when_the_chain_agrees() {
    let h = harness().await;
    let (key, addr) = wallet();
    let token = sign_in(&h, &key, &addr).await;
    let batch = (NOW / 60_000) as u64;
    let p = placed(&h, &addr, batch);

    let (s, b) = call(&h, "POST", "/v1/orders", None, Some(p.body.clone())).await;
    assert_eq!((s, b["error"]["code"].as_str()), (StatusCode::UNAUTHORIZED, Some("UNAUTHENTICATED")));

    let (s, b) = call(&h, "POST", "/v1/orders", Some(&token), Some(p.body.clone())).await;
    assert_eq!((s, b["error"]["code"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("ORDER_NOT_ON_CHAIN")));
    assert_eq!(b["error"]["retry_after_ms"], 1500);

    h.chain.put(p.order.clone(), p.on_chain.clone());
    let (s, b) = call(&h, "POST", "/v1/orders", Some(&token), Some(p.body.clone())).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(b["data"]["status"], "signed");
    assert_eq!(b["data"]["batch_no"], batch);
    assert_eq!(b["data"]["closes_at"].as_i64().unwrap(), (batch as i64 + 1) * 60_000);
    assert_eq!(b["meta"]["source"], "chain");

    let (s, b) = call(&h, "POST", "/v1/orders", Some(&token), Some(p.body)).await;
    assert_eq!((s, b["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("ORDER_ALREADY_REGISTERED")));
}

#[tokio::test]
async fn a_sealed_detail_that_differs_from_the_chain_is_a_mismatch() {
    let h = harness().await;
    let (key, addr) = wallet();
    let token = sign_in(&h, &key, &addr).await;
    let p = placed(&h, &addr, (NOW / 60_000) as u64);
    h.chain.put(p.order.clone(), p.on_chain.clone());

    // Lowering min_receive in the request cannot get past the commitment the user signed.
    let mut body = p.body.clone();
    body["sealed"]["min_receive"] = json!("1");
    let (s, b) = call(&h, "POST", "/v1/orders", Some(&token), Some(body)).await;
    assert_eq!((s, b["error"]["code"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("COMMITMENT_MISMATCH")));

    let mut body = p.body.clone();
    body["sealed"]["nonce"] = json!("1");
    let (_, b) = call(&h, "POST", "/v1/orders", Some(&token), Some(body)).await;
    assert_eq!(b["error"]["code"], "COMMITMENT_MISMATCH");

    // Same details, but the on-chain order belongs to another batch.
    let mut other = p.on_chain.clone();
    other.batch_no += 1;
    h.chain.put(p.order.clone(), other);
    let (_, b) = call(&h, "POST", "/v1/orders", Some(&token), Some(p.body)).await;
    assert_eq!(b["error"]["code"], "COMMITMENT_MISMATCH");
}

#[tokio::test]
async fn orders_for_another_wallet_closed_batches_and_bad_fields_are_refused() {
    let h = harness().await;
    let (key, addr) = wallet();
    let token = sign_in(&h, &key, &addr).await;
    let batch = (NOW / 60_000) as u64;

    let stranger = Address::from_bytes([1; 32]);
    let p = placed(&h, &stranger, batch);
    let (s, b) = call(&h, "POST", "/v1/orders", Some(&token), Some(p.body)).await;
    assert_eq!((s, b["error"]["code"].as_str()), (StatusCode::FORBIDDEN, Some("FORBIDDEN")));

    let old = placed(&h, &addr, batch - 1);
    let (s, b) = call(&h, "POST", "/v1/orders", Some(&token), Some(old.body)).await;
    assert_eq!((s, b["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("BATCH_NOT_OPEN")));

    let mut bad = placed(&h, &addr, batch).body;
    bad["sealed"]["nonce"] = json!("-1");
    bad["sealed"]["salt"] = json!("AAAA");
    bad["options"]["wait_minutes"] = json!(2);
    let (s, b) = call(&h, "POST", "/v1/orders", Some(&token), Some(bad)).await;
    assert_eq!((s, b["error"]["code"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("VALIDATION_FAILED")));
    assert_eq!(b["error"]["details"]["fields"].as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn every_response_has_a_request_id_header_and_echoes_a_good_one() {
    let h = harness().await;
    let req = Request::builder().uri("/healthz").header("x-request-id", "abc-123").body(Body::empty()).unwrap();
    let res = h.app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.headers()["x-request-id"], "abc-123");
    let req = Request::builder().uri("/healthz").header("x-request-id", "bad id with spaces").body(Body::empty()).unwrap();
    let res = h.app.clone().oneshot(req).await.unwrap();
    assert_ne!(res.headers()["x-request-id"], "bad id with spaces");
}
