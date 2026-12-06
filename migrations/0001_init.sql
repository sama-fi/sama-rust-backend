-- Copied from API-CONTRACT-SAMA.md section 24 (Postgres 16). Not yet run against a database: the API crate still uses
-- in-memory stores. Run it with `sqlx migrate run` once the db crate lands, and fix any statement the server rejects.

CREATE TABLE assets (
  symbol TEXT PRIMARY KEY, name TEXT NOT NULL, kind TEXT NOT NULL CHECK (kind IN ('stock','cash')),
  issuer TEXT NOT NULL, mint TEXT NOT NULL UNIQUE, decimals SMALLINT NOT NULL,
  token_program TEXT NOT NULL, coingecko_id TEXT, description TEXT,
  tradable BOOLEAN NOT NULL DEFAULT TRUE, exclusion_reason TEXT, exclusion_detail TEXT,
  sort_order INT NOT NULL DEFAULT 0
);

CREATE TABLE price_snapshots (
  id TEXT PRIMARY KEY, fetched_at BIGINT NOT NULL, source TEXT NOT NULL,
  prices JSONB NOT NULL,
  cross_check JSONB, posted_batch_no BIGINT, posted_tx TEXT
);
CREATE INDEX ON price_snapshots (fetched_at DESC);

CREATE TABLE batches (
  batch_no BIGINT PRIMARY KEY, pda TEXT NOT NULL UNIQUE,
  state TEXT NOT NULL CHECK (state IN ('open','sealed','priced','rejected','settling','settled')),
  opens_at BIGINT NOT NULL, closes_at BIGINT NOT NULL,
  sealed_sig TEXT, sealed_slot BIGINT, priced_sig TEXT, priced_slot BIGINT, settled_sig TEXT, settled_slot BIGINT, settled_at BIGINT,
  price_snapshot_id TEXT REFERENCES price_snapshots(id),
  rejected_reason TEXT, rejected_detail TEXT,
  orders INT NOT NULL DEFAULT 0, rings INT NOT NULL DEFAULT 0,
  volume_usd NUMERIC(38,12) NOT NULL DEFAULT 0, matched_usd NUMERIC(38,12) NOT NULL DEFAULT 0, jupiter_usd NUMERIC(38,12) NOT NULL DEFAULT 0,
  saved_usd NUMERIC(38,12), verification TEXT NOT NULL DEFAULT 'pending'
);
CREATE INDEX ON batches (state, batch_no DESC);

CREATE TABLE wallets (
  address TEXT PRIMARY KEY, first_seen BIGINT NOT NULL, tx_count INT NOT NULL DEFAULT 0,
  volume_usd NUMERIC(38,12) NOT NULL DEFAULT 0, saved_usd NUMERIC(38,12), is_agent BOOLEAN NOT NULL DEFAULT FALSE
);

CREATE TABLE orders (
  order_pda TEXT PRIMARY KEY, batch_no BIGINT NOT NULL REFERENCES batches(batch_no),
  owner TEXT NOT NULL REFERENCES wallets(address), group_id TEXT, agent BOOLEAN NOT NULL DEFAULT FALSE,
  status TEXT NOT NULL, place_sig TEXT NOT NULL,
  sell_mint TEXT NOT NULL, sell_amount BIGINT NOT NULL,
  commitment BYTEA NOT NULL,
  -- sealed: only shown to the public once the batch is settled
  buy_mint TEXT, min_receive BIGINT, nonce BIGINT, salt BYTEA,
  route_remainder BOOLEAN NOT NULL DEFAULT TRUE, wait_minutes SMALLINT NOT NULL DEFAULT 5,
  usd_value NUMERIC(38,12) NOT NULL, quote_id TEXT,
  filled_sell BIGINT NOT NULL DEFAULT 0, received BIGINT NOT NULL DEFAULT 0,
  created_at BIGINT NOT NULL, updated_at BIGINT NOT NULL, expires_at BIGINT NOT NULL
);
CREATE INDEX ON orders (owner, created_at DESC);
CREATE INDEX ON orders (batch_no, status);
CREATE INDEX ON orders (group_id) WHERE group_id IS NOT NULL;

CREATE TABLE order_events (
  id BIGSERIAL PRIMARY KEY, order_pda TEXT NOT NULL REFERENCES orders(order_pda),
  step TEXT NOT NULL, at BIGINT NOT NULL, tx TEXT, slot BIGINT
);
CREATE INDEX ON order_events (order_pda, at);

CREATE TABLE rings (
  ring_id TEXT PRIMARY KEY, batch_no BIGINT NOT NULL REFERENCES batches(batch_no),
  signature TEXT NOT NULL UNIQUE, slot BIGINT NOT NULL, ts BIGINT NOT NULL,
  path TEXT[] NOT NULL, volume_usd NUMERIC(38,12) NOT NULL, saved_usd NUMERIC(38,12),
  compute_units INT, tx_size_bytes INT          -- NULL until measured
);
CREATE INDEX ON rings (batch_no);
CREATE INDEX ON rings (ts DESC);

CREATE TABLE fills (
  id BIGSERIAL PRIMARY KEY, order_pda TEXT NOT NULL REFERENCES orders(order_pda),
  ring_id TEXT REFERENCES rings(ring_id), kind TEXT NOT NULL CHECK (kind IN ('ring','jupiter','returned')),
  sell_amount BIGINT NOT NULL, receive_amount BIGINT NOT NULL, signature TEXT NOT NULL, ts BIGINT NOT NULL,
  jupiter_quote JSONB, saved_usd NUMERIC(38,12)
);
CREATE INDEX ON fills (order_pda);
CREATE INDEX ON fills (ring_id);

CREATE TABLE verifications (
  batch_no BIGINT PRIMARY KEY REFERENCES batches(batch_no), status TEXT NOT NULL,
  checks JSONB NOT NULL, checked_at BIGINT NOT NULL, verifier_rpc TEXT NOT NULL
);

CREATE TABLE gap_samples (
  id BIGSERIAL PRIMARY KEY, pair TEXT NOT NULL, ts BIGINT NOT NULL, market_open BOOLEAN NOT NULL,
  via_usdc_cost_bps NUMERIC(10,4) NOT NULL, cross_cost_bps NUMERIC(10,4) NOT NULL, gap_bps NUMERIC(10,4) NOT NULL,
  jupiter_quotes JSONB NOT NULL, snapshot_id TEXT REFERENCES price_snapshots(id)
);
CREATE INDEX ON gap_samples (pair, ts DESC);

CREATE TABLE pair_stats_24h (
  pair TEXT PRIMARY KEY, people INT, agents INT, matched_usd NUMERIC(38,12), swaps INT,
  avg_saved_pct DOUBLE PRECISION, wait_seconds INT, samples INT, last_match_at BIGINT, status TEXT, updated_at BIGINT
);
CREATE TABLE daily_stats (day DATE PRIMARY KEY, volume_usd NUMERIC(38,12), tx INT, saved_usd NUMERIC(38,12));

CREATE TABLE transfers (
  signature TEXT NOT NULL, ix_index INT NOT NULL, ts BIGINT NOT NULL, wallet TEXT NOT NULL, counterparty TEXT NOT NULL,
  direction TEXT NOT NULL CHECK (direction IN ('in','out')), mint TEXT NOT NULL, amount BIGINT NOT NULL,
  PRIMARY KEY (signature, ix_index, wallet)
);
CREATE INDEX ON transfers (wallet, ts DESC);

CREATE TABLE auth_nonces (nonce TEXT PRIMARY KEY, address TEXT NOT NULL, domain TEXT NOT NULL, expires_at BIGINT NOT NULL, used BOOLEAN NOT NULL DEFAULT FALSE);
CREATE TABLE sessions (sid UUID PRIMARY KEY, address TEXT NOT NULL, family UUID NOT NULL, refresh_hash BYTEA NOT NULL UNIQUE, expires_at BIGINT NOT NULL, revoked BOOLEAN NOT NULL DEFAULT FALSE, created_at BIGINT NOT NULL);
CREATE TABLE user_settings (address TEXT PRIMARY KEY, settings JSONB NOT NULL, updated_at BIGINT NOT NULL);
CREATE TABLE user_targets (address TEXT PRIMARY KEY, target JSONB NOT NULL, updated_at BIGINT NOT NULL);
