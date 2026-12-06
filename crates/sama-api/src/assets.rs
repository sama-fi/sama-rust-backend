//! The tradable universe. It is loaded from a JSON file (`SAMA_ASSETS_FILE`, see `assets/devnet.json`), which is
//! generated from the real mainnet token list and the devnet clones. Without a file the binary falls back to five
//! PLACEHOLDERS [CEK] so tests and a bare `cargo run` still work; they are never presented as real mints.

use crate::dto::{AssetKind, TokenProgramName};
use sama_coingecko::CoinRef;
use sama_types::{Address, Symbol};
use serde::Deserialize;
use std::collections::BTreeSet;

#[derive(Clone, Debug)]
pub struct AssetDef {
    pub symbol: Symbol,
    /// What people read: `NVDAx` (xStocks), `NVDAon` (Ondo), `USDC`.
    pub label: String,
    pub name: String,
    pub kind: AssetKind,
    pub issuer: String,
    pub mint: Address,
    pub decimals: u8,
    pub token_program: TokenProgramName,
    pub coingecko_id: String,
}

#[derive(Deserialize)]
struct Row {
    symbol: String,
    label: String,
    name: String,
    kind: String,
    issuer: String,
    mint: String,
    decimals: u8,
    token_program: String,
    coingecko_id: String,
}

/// Parses the asset file. Every mint must be a valid address; symbols and mints must be unique.
pub fn from_json(text: &str) -> Result<Vec<AssetDef>, String> {
    let rows: Vec<Row> = serde_json::from_str(text).map_err(|e| format!("assets file: {e}"))?;
    let (mut symbols, mut mints) = (BTreeSet::new(), BTreeSet::new());
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let kind = match r.kind.as_str() {
            "stock" => AssetKind::Stock,
            "cash" => AssetKind::Cash,
            k => return Err(format!("{}: unknown kind {k}", r.symbol)),
        };
        let token_program = match r.token_program.as_str() {
            "token" => TokenProgramName::Token,
            "token-2022" => TokenProgramName::Token2022,
            p => return Err(format!("{}: unknown token program {p}", r.symbol)),
        };
        let mint = Address::parse(&r.mint).map_err(|e| format!("{}: mint: {e}", r.symbol))?;
        let symbol = Symbol::new(&r.symbol);
        if !symbols.insert(symbol.0.clone()) || !mints.insert(r.mint.clone()) {
            return Err(format!("{}: duplicate symbol or mint", r.symbol));
        }
        out.push(AssetDef { symbol, label: r.label, name: r.name, kind, issuer: r.issuer, mint, decimals: r.decimals, token_program, coingecko_id: r.coingecko_id });
    }
    Ok(out)
}

fn def(symbol: &str, name: &str, kind: AssetKind, seed: u8, decimals: u8, program: TokenProgramName, cg: &str) -> AssetDef {
    let s = Symbol::new(symbol);
    let label = s.label();
    AssetDef { symbol: s, label, name: name.into(), kind, issuer: "[CEK]".into(), mint: Address::from_bytes([seed; 32]), decimals, token_program: program, coingecko_id: cg.into() }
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
    defs.iter().map(|d| CoinRef { symbol: d.symbol.clone(), coingecko_id: d.coingecko_id.clone() }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROW: &str = r#"{"symbol":"NVDAX","label":"NVDAx","name":"NVIDIA xStock","kind":"stock","issuer":"xstocks","mint":"4gSGDX3WKpVM2ApPu2kkftFNWwc2t9oaawf7B797LJCR","decimals":8,"token_program":"token-2022","coingecko_id":"nvidia-xstock"}"#;

    #[test]
    fn a_valid_file_loads_with_its_label() {
        let defs = from_json(&format!("[{ROW}]")).unwrap();
        assert_eq!(defs.len(), 1);
        assert_eq!(defs[0].label, "NVDAx");
        assert_eq!(defs[0].coingecko_id, "nvidia-xstock");
    }

    #[test]
    fn duplicates_and_bad_mints_are_refused() {
        assert!(from_json(&format!("[{ROW},{ROW}]")).is_err());
        assert!(from_json(&ROW.replace("4gSGDX3WKpVM2ApPu2kkftFNWwc2t9oaawf7B797LJCR", "nope")).is_err());
        assert!(from_json(&format!("[{}]", ROW.replace("\"stock\"", "\"bond\""))).is_err());
    }
}
