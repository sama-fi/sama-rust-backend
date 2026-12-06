//! SAMA public API (API-CONTRACT-SAMA.md). This crate is the P0 slice: system, auth, assets, prices, current batch,
//! quote and order registration. Everything else in the contract lands as the indexer, engine and verifier do.

pub mod app;
pub mod assets;
pub mod auth;
pub mod chain;
pub mod dto;
pub mod envelope;
pub mod error;
pub mod request_id;
pub mod routes;
pub mod state;
