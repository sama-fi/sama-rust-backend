# sama-backend-rust

Rust backend for SAMA on Solana. Implements `API-CONTRACT-SAMA.md`. This is a **skeleton**: the P0 read and order-registration endpoints work against fakes; indexer, engine, verifier and Gap Monitor do not exist yet.

## Crates

| Crate | State |
| --- | --- |
| `sama-types` | `Address` (validated 32-byte base58), `Money` (decimal string), `Atoms` (u64 string), `Symbol`, `circle_id` |
| `sama-coingecko` | `PriceSource` trait, CoinGecko client, `PriceCache` (a failed refresh keeps the old timestamp, so staleness is real), `us_market_open` (DST-aware, **no holidays**) |
| `sama-jupiter` | `QuoteSource` trait and quote client (comparison + Gap Monitor only). Not yet called by the API: `quote.jupiter.available` is always `false` |
| `sama-api` | axum router, envelope, 34 error codes, request id, SIWS auth + JWT + rotating refresh, P0 handlers, ts-rs DTOs |

## What `sama-api` serves today

`GET /healthz`, `GET /readyz`, and under `/v1`: `config`, `auth/challenge`, `auth/session`, `auth/refresh`, `auth/logout`, `me`, `assets`, `prices`, `batches/current`, `POST quote`, `POST orders`.

`POST /v1/orders` is the important one: it recomputes `sha256(owner ‖ nonce_le ‖ buy_mint ‖ min_receive_le ‖ salt)` from the sealed details and compares it with the order account on chain (owner, batch, sell mint, amount too). A client cannot loosen `min_receive` after signing.

## Not built yet (and what that means)

- **Chain reader**: `FakeChain` only. The binary starts with an empty one, so no real order can be registered yet.
- **Batch clock**: derived from wall time (`now / batch_duration`), not from the program.
- **Volumes** (`volume_24h_usd`, `matched_24h_usd`) are `"0"` until the indexer exists. **`saved_usd` is always null**: no saving claim without Gap Monitor samples.
- **Auth/orders storage** is in memory (lost on restart). `migrations/0001_init.sql` is the contract's schema, **not yet run against Postgres**.
- No rate limiting, no `Idempotency-Key` handling, no WebSocket `/v1/stream`, CORS is wide open.
- `assets.rs` mints and CoinGecko ids are **placeholders** (`[CEK]`).
- Remaining endpoints of the contract (portfolio, circles, proofs, activity, rebalance...) are not implemented.

## Build (Windows)

MSVC is not installed here, and Git Bash's `link.exe` shadows it. Use the GNU toolchain from **PowerShell**:

```powershell
$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-gnu"
cargo test --workspace
```

`cargo test -p sama-api` also exports the TypeScript types to `crates/sama-api/bindings/` (`TS_RS_EXPORT_DIR`, set in `.cargo/config.toml`). Then in `sama-packages`: `bun run types:export`.

## Run

```powershell
$env:SAMA_JWT_SECRET = "<32+ random characters>"
$env:COINGECKO_API_KEY = "<demo key>"   # optional
cargo run -p sama-api                    # 127.0.0.1:8080, override with SAMA_BIND
```
