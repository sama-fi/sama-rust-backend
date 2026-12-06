//! Primitives shared by every SAMA crate. They are the Rust side of `@sama/shared`: decimals and atoms travel as
//! strings, times as epoch milliseconds, and an address is checked once, at the edge.

use rust_decimal::Decimal;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use ts_rs::TS;

/// Epoch milliseconds, UTC. A JSON number (safe far below 2^53).
pub type Ms = i64;

/// Token symbol without the on-chain suffix: `NVDA`, `USDC`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(transparent)]
#[ts(type = "string")]
pub struct Symbol(pub String);

impl Symbol {
    pub fn new(s: impl Into<String>) -> Self {
        Self(s.into().to_ascii_uppercase())
    }
    pub fn is_cash(&self) -> bool {
        self.0 == "USDC"
    }
    /// Label shown to people: stocks carry an `x`, USDC does not.
    pub fn label(&self) -> String {
        if self.is_cash() { self.0.clone() } else { format!("{}x", self.0) }
    }
}

impl fmt::Display for Symbol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ParseError {
    #[error("not a base58 address")]
    BadAddress,
    #[error("not an integer amount")]
    BadAtoms,
}

/// A base58 account, mint or PDA that decodes to exactly 32 bytes. Validated on construction, so the rest of the
/// code never holds a malformed one. Does not check the point is on or off the curve.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, TS)]
#[ts(type = "string")]
pub struct Address(String);

impl Address {
    pub fn parse(s: &str) -> Result<Self, ParseError> {
        if !(32..=44).contains(&s.len()) {
            return Err(ParseError::BadAddress);
        }
        match bs58::decode(s).into_vec() {
            Ok(bytes) if bytes.len() == 32 => Ok(Self(s.to_owned())),
            _ => Err(ParseError::BadAddress),
        }
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    pub fn to_bytes(&self) -> [u8; 32] {
        let mut out = [0u8; 32];
        // Construction guarantees 32 bytes.
        if let Ok(v) = bs58::decode(&self.0).into_vec() {
            out.copy_from_slice(&v);
        }
        out
    }
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bs58::encode(bytes).into_string())
    }
    /// `7xKp…3fQe`, the label used where the full address is not shown.
    pub fn short(&self) -> String {
        format!("{}…{}", &self.0[..4], &self.0[self.0.len() - 4..])
    }
}

impl fmt::Debug for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Address({})", self.short())
    }
}
impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl Serialize for Address {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}
impl<'de> Deserialize<'de> for Address {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Address::parse(&s).map_err(serde::de::Error::custom)
    }
}

/// A decimal amount or price. Always a JSON string (`"12.345678"`), never a float.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS, Default)]
#[serde(transparent)]
#[ts(type = "string")]
pub struct Money(#[serde(with = "rust_decimal::serde::str")] pub Decimal);

impl Money {
    pub const ZERO: Money = Money(Decimal::ZERO);
    pub fn new(d: Decimal) -> Self {
        Self(d)
    }
    pub fn from_i64(n: i64) -> Self {
        Self(Decimal::from(n))
    }
}
impl From<Decimal> for Money {
    fn from(d: Decimal) -> Self {
        Self(d)
    }
}

/// An integer token amount in the mint's smallest unit. A JSON string because a `u64` can pass 2^53.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, TS, Default)]
#[ts(type = "string")]
pub struct Atoms(pub u64);

impl Serialize for Atoms {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(&self.0)
    }
}
impl<'de> Deserialize<'de> for Atoms {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
            return Err(serde::de::Error::custom(ParseError::BadAtoms));
        }
        s.parse::<u64>().map(Atoms).map_err(|_| serde::de::Error::custom(ParseError::BadAtoms))
    }
}

/// Circle ids are the two symbols, lowercased and sorted: `nflx-nvda`.
pub fn circle_id(a: &Symbol, b: &Symbol) -> String {
    let mut parts = [a.0.to_ascii_lowercase(), b.0.to_ascii_lowercase()];
    parts.sort();
    parts.join("-")
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADDR: &str = "11111111111111111111111111111111"; // 32 zero bytes

    #[test]
    fn address_must_decode_to_32_bytes() {
        assert!(Address::parse(ADDR).is_ok());
        assert_eq!(Address::parse("nope"), Err(ParseError::BadAddress));
        assert_eq!(Address::parse(&"1".repeat(33)), Err(ParseError::BadAddress)); // 33 bytes
        assert_eq!(Address::parse("0OIl0OIl0OIl0OIl0OIl0OIl0OIl0OIl0OIl"), Err(ParseError::BadAddress)); // not base58
    }

    #[test]
    fn address_round_trips_bytes() {
        let a = Address::from_bytes([7u8; 32]);
        assert_eq!(Address::parse(a.as_str()).unwrap().to_bytes(), [7u8; 32]);
    }

    #[test]
    fn address_json_rejects_garbage() {
        assert!(serde_json::from_str::<Address>("\"abc\"").is_err());
        assert!(serde_json::from_str::<Address>(&format!("\"{ADDR}\"")).is_ok());
    }

    #[test]
    fn money_and_atoms_are_strings_on_the_wire() {
        let m = Money::new("12.50".parse().unwrap());
        assert_eq!(serde_json::to_string(&m).unwrap(), "\"12.50\"");
        assert_eq!(serde_json::to_string(&Atoms(u64::MAX)).unwrap(), "\"18446744073709551615\"");
        assert_eq!(serde_json::from_str::<Atoms>("\"18446744073709551615\"").unwrap(), Atoms(u64::MAX));
    }

    #[test]
    fn atoms_reject_non_integers_and_overflow() {
        for bad in ["\"-1\"", "\"1.5\"", "\"\"", "\"18446744073709551616\"", "12"] {
            assert!(serde_json::from_str::<Atoms>(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn labels_and_circle_ids() {
        assert_eq!(Symbol::new("nvda").label(), "NVDAx");
        assert_eq!(Symbol::new("usdc").label(), "USDC");
        assert_eq!(circle_id(&Symbol::new("NVDA"), &Symbol::new("NFLX")), "nflx-nvda");
    }
}
