//! What the API needs to read from Solana. The real implementation (RPC or the indexer's Postgres) comes with the
//! indexer; until then `FakeChain` lets every handler be tested.

use async_trait::async_trait;
use sama_types::{Address, Atoms, Ms};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Mutex;

/// The `Order` account as the program stores it (draft layout, PRD 6.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OnChainOrder {
    pub owner: Address,
    pub commitment: [u8; 32],
    pub batch_no: u64,
    pub sell_mint: Address,
    pub sell_amount: Atoms,
    pub expires_at: Ms,
}

#[async_trait]
pub trait Chain: Send + Sync {
    /// `None` when the account does not exist (yet) at the confirmed commitment level.
    async fn order(&self, order: &Address) -> anyhow::Result<Option<OnChainOrder>>;
    async fn healthy(&self) -> bool;
}

#[derive(Default)]
pub struct FakeChain {
    orders: Mutex<HashMap<Address, OnChainOrder>>,
}

impl FakeChain {
    pub fn put(&self, key: Address, order: OnChainOrder) {
        if let Ok(mut m) = self.orders.lock() {
            m.insert(key, order);
        }
    }
}

#[async_trait]
impl Chain for FakeChain {
    async fn order(&self, order: &Address) -> anyhow::Result<Option<OnChainOrder>> {
        let m = self.orders.lock().map_err(|_| anyhow::anyhow!("chain lock poisoned"))?;
        Ok(m.get(order).cloned())
    }
    async fn healthy(&self) -> bool {
        true
    }
}

/// `sha256(owner || nonce_le(u64) || buy_mint || min_receive_le(u64) || salt[32])`. Must equal `commitment()` in
/// `sdk-sama` and in the contract; `vectors.json` pins all three.
pub fn commitment(owner: &Address, nonce: u64, buy_mint: &Address, min_receive: Atoms, salt: &[u8; 32]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(owner.to_bytes());
    h.update(nonce.to_le_bytes());
    h.update(buy_mint.to_bytes());
    h.update(min_receive.0.to_le_bytes());
    h.update(salt);
    h.finalize().into()
}
