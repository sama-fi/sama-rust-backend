//! Sign-In With Solana: a one-time nonce, an ed25519 signature over the exact message, then a short JWT plus a rotating
//! refresh token (API contract section 2). In-memory store for now; Postgres/Redis replaces it without touching callers.

use crate::error::{ApiError, ErrorCode};
use crate::state::AppState;
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use base64::Engine;
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use jsonwebtoken::{decode, encode, Algorithm, DecodingKey, EncodingKey, Header, Validation};
use rand::RngCore;
use sama_types::{Address, Ms};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

pub const NONCE_TTL_MS: i64 = 5 * 60_000;
pub const ACCESS_TTL_MS: i64 = 15 * 60_000;
pub const REFRESH_TTL_MS: i64 = 30 * 24 * 3_600_000;

struct Pending {
    address: Address,
    message: String,
    expires_at: Ms,
}
struct Refresh {
    address: Address,
    family: String,
    expires_at: Ms,
}

#[derive(Default)]
pub struct AuthStore {
    nonces: Mutex<HashMap<String, Pending>>,
    refresh: Mutex<HashMap<String, Refresh>>,
    revoked_families: Mutex<HashSet<String>>,
}

#[derive(Serialize, Deserialize)]
struct Claims {
    sub: String,
    sid: String,
    iat: i64,
    exp: i64,
}

fn poisoned(what: &str) -> ApiError {
    ApiError::internal(anyhow::anyhow!("{what} lock poisoned"))
}

pub fn random_hex(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// `2026-12-06T10:00:00.000Z` without a date library.
pub fn iso(ms: Ms) -> String {
    let days = ms.div_euclid(86_400_000);
    let rem = ms.rem_euclid(86_400_000);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z", rem / 3_600_000, rem / 60_000 % 60, rem / 1000 % 60, rem % 1000)
}

impl AuthStore {
    pub fn challenge(&self, cfg: &crate::state::Config, address: &Address, domain: &str, now: Ms) -> Result<crate::dto::AuthChallenge, ApiError> {
        if !cfg.allowed_domains.iter().any(|d| d == domain) {
            return Err(ApiError::validation(vec![("domain", "This domain is not allowed.")]));
        }
        let nonce = random_hex(8);
        let expires_at = now + NONCE_TTL_MS;
        let message = format!(
            "{domain} wants you to sign in with your Solana account:\n{address}\n\nSign in to SAMA. This does not move funds.\n\nURI: https://{domain}\nVersion: 1\nChain ID: {}\nNonce: {nonce}\nIssued At: {}\nExpiration Time: {}",
            cfg.cluster,
            iso(now),
            iso(expires_at)
        );
        let mut m = self.nonces.lock().map_err(|_| poisoned("nonce"))?;
        m.retain(|_, p| p.expires_at > now);
        m.insert(nonce.clone(), Pending { address: address.clone(), message: message.clone(), expires_at });
        Ok(crate::dto::AuthChallenge { nonce, message, issued_at: now, expires_at })
    }

    pub fn open_session(&self, cfg: &crate::state::Config, address: &Address, message: &str, signature_b64: &str, now: Ms) -> Result<crate::dto::AuthSession, ApiError> {
        let nonce = message.lines().find_map(|l| l.strip_prefix("Nonce: ")).ok_or_else(|| ApiError::new(ErrorCode::NonceInvalid, "The sign-in message has no nonce."))?.to_owned();
        // One use, whether or not the rest checks out.
        let pending = self.nonces.lock().map_err(|_| poisoned("nonce"))?.remove(&nonce);
        let pending = pending.ok_or_else(|| ApiError::new(ErrorCode::NonceInvalid, "Ask for a new sign-in message."))?;
        if pending.expires_at <= now {
            return Err(ApiError::new(ErrorCode::NonceInvalid, "The sign-in message expired."));
        }
        if &pending.address != address || pending.message != message {
            return Err(ApiError::new(ErrorCode::SignatureInvalid, "The message is not the one we sent."));
        }
        let sig_bytes = base64::engine::general_purpose::STANDARD.decode(signature_b64).map_err(|_| ApiError::new(ErrorCode::SignatureInvalid, "The signature is not valid base64."))?;
        let sig = Signature::from_slice(&sig_bytes).map_err(|_| ApiError::new(ErrorCode::SignatureInvalid, "The signature has the wrong length."))?;
        let key = VerifyingKey::from_bytes(&address.to_bytes()).map_err(|_| ApiError::new(ErrorCode::SignatureInvalid, "That address cannot sign."))?;
        key.verify(message.as_bytes(), &sig).map_err(|_| ApiError::new(ErrorCode::SignatureInvalid, "The signature does not match this wallet."))?;
        self.issue(cfg, address, random_hex(8), now)
    }

    fn issue(&self, cfg: &crate::state::Config, address: &Address, family: String, now: Ms) -> Result<crate::dto::AuthSession, ApiError> {
        let access_expires_at = now + ACCESS_TTL_MS;
        let claims = Claims { sub: address.to_string(), sid: family.clone(), iat: now / 1000, exp: access_expires_at / 1000 };
        let access_token = encode(&Header::new(Algorithm::HS256), &claims, &EncodingKey::from_secret(&cfg.jwt_secret)).map_err(ApiError::internal)?;
        let refresh_token = random_hex(32);
        let refresh_expires_at = now + REFRESH_TTL_MS;
        self.refresh.lock().map_err(|_| poisoned("refresh"))?.insert(refresh_token.clone(), Refresh { address: address.clone(), family, expires_at: refresh_expires_at });
        Ok(crate::dto::AuthSession { access_token, access_expires_at, refresh_token, refresh_expires_at, address: address.clone() })
    }

    /// Rotates: the old token dies. A token that was already rotated is simply unknown, so it cannot be replayed.
    pub fn rotate(&self, cfg: &crate::state::Config, token: &str, now: Ms) -> Result<crate::dto::AuthSession, ApiError> {
        let old = self.refresh.lock().map_err(|_| poisoned("refresh"))?.remove(token);
        let Some(old) = old else {
            return Err(ApiError::new(ErrorCode::Unauthenticated, "Sign in again."));
        };
        let revoked = self.revoked_families.lock().map_err(|_| poisoned("revoked"))?.contains(&old.family);
        if old.expires_at <= now || revoked {
            return Err(ApiError::new(ErrorCode::TokenExpired, "Your session ended. Sign in again."));
        }
        self.issue(cfg, &old.address, old.family, now)
    }

    pub fn logout(&self, token: &str) {
        let family = self.refresh.lock().ok().and_then(|mut m| m.remove(token)).map(|r| r.family);
        if let (Some(f), Ok(mut r)) = (family, self.revoked_families.lock()) {
            r.insert(f);
        }
    }

    pub fn verify_access(&self, cfg: &crate::state::Config, token: &str, now: Ms) -> Result<Address, ApiError> {
        let mut v = Validation::new(Algorithm::HS256);
        v.leeway = 0;
        v.validate_exp = false; // checked below against the injected clock, so tests do not depend on wall time
        v.required_spec_claims = HashSet::from(["exp".to_owned(), "sub".to_owned()]);
        let data = decode::<Claims>(token, &DecodingKey::from_secret(&cfg.jwt_secret), &v).map_err(|_| ApiError::unauthenticated())?;
        if data.claims.exp * 1000 <= now {
            return Err(ApiError::new(ErrorCode::TokenExpired, "Your session expired."));
        }
        if self.revoked_families.lock().map(|r| r.contains(&data.claims.sid)).unwrap_or(false) {
            return Err(ApiError::unauthenticated());
        }
        Address::parse(&data.claims.sub).map_err(|_| ApiError::unauthenticated())
    }
}

/// The signed-in wallet. Taking this as a handler argument is what makes an endpoint private.
pub struct AuthUser(pub Address);

impl FromRequestParts<Arc<AppState>> for AuthUser {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, state: &Arc<AppState>) -> Result<Self, Self::Rejection> {
        let token = parts.headers.get("authorization").and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).ok_or_else(ApiError::unauthenticated)?;
        state.auth.verify_access(&state.cfg, token, state.now()).map(AuthUser)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_matches_known_instants() {
        assert_eq!(iso(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso(1_765_015_200_000), "2025-12-06T10:00:00.000Z");
        assert_eq!(iso(951_782_400_000), "2000-02-29T00:00:00.000Z");
    }
}
