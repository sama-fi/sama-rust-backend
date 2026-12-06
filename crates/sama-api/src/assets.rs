//! The tradable universe. [CEK] Mints and CoinGecko ids below are PLACEHOLDERS for the skeleton: replace them with
//! the issuer's published mints and verified CoinGecko ids before any deployment (PRD section 4 and 14).

use crate::dto::{AssetKind, TokenProgramName};
use sama_coingecko::CoinRef;
use sama_types::{Address, Symbol};

#[derive(Clone, Debug)]
pub struct AssetDef {
    pub symbol: Symbol,
    pub name: &'static str,
    pub kind: AssetKind,
    pub issuer: &'static str,
    pub mint: Address,
    pub decimals: u8,
    pub token_program: TokenProgramName,
    pub coingecko_id: &'static str,
}

fn def(symbol: &str, name: &'static str, kind: AssetKind, seed: u8, decimals: u8, program: TokenProgramName, cg: &'static str) -> AssetDef {
    AssetDef { symbol: Symbol::new(symbol), name, kind, issuer: "[CEK]", mint: Address::from_bytes([seed; 32]), decimals, token_program: program, coingecko_id: cg }
}

pub fn placeholder_universe() -> Vec<AssetDef> {
    use AssetKind::*;
    use TokenProgramName::*;
    vec![
        def("USDC", "USD Coin", Cash, 1, 6, Token, "usd-coin"),
        def("NVDA", "NVIDIA", Stock, 2, 8, Token2022, "[CEK]-nvda"),
        def("TSLA", "Tesla", Stock, 3, 8, Token2022, "[CEK]-tsla"),
        def("AAPL", "Apple", Stock, 4, 8, Token2022, "[CEK]-aapl"),
        def("NFLX", "Netflix", Stock, 5, 8, Token2022, "[CEK]-nflx"),
    ]
}

pub fn coin_refs(defs: &[AssetDef]) -> Vec<CoinRef> {
    defs.iter().map(|d| CoinRef { symbol: d.symbol.clone(), coingecko_id: d.coingecko_id.to_owned() }).collect()
}
