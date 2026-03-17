//! Application-level pepper for password hashing, injected at compile time via
//! the `OO_APP_PEPPER` environment variable.

use anyhow::{Result, bail};
use base64::Engine;
use std::sync::OnceLock;
use veilid_core::{CryptoSystemGuard, Crypto, VALID_CRYPTO_KINDS, VeilidComponentGuard};

use crate::veilid::veilid_core::get_veilid_api;

/// Lazily initialized compile-time pepper for Veilid's `hash_password`.
/// The pepper is stored base64-encoded in the environment and decoded at runtime.
static APP_PEPPER: OnceLock<Option<Vec<u8>>> = OnceLock::new();

/// Cached Crypto component guard (Arc internally, lives for the process).
static CRYPTO: tokio::sync::OnceCell<VeilidComponentGuard<'static, Crypto>> =
    tokio::sync::OnceCell::const_new();

/// Returns the application pepper bytes, or an error if `OO_APP_PEPPER` was not set at build time.
/// The pepper is expected to be base64-encoded in the environment variable.
pub fn app_pepper() -> Result<&'static [u8]> {
    let pepper = APP_PEPPER.get_or_init(|| {
        option_env!("OO_APP_PEPPER")
            .filter(|s| !s.is_empty())
            .map(str::trim) // Trim whitespace/newlines that might be in the env var
            .and_then(|s| base64::engine::general_purpose::STANDARD.decode(s).ok())
    });
    match pepper {
        Some(p) => Ok(p),
        None => bail!("OO_APP_PEPPER must be set at build time, be a valid base64 string, and not be empty"),
    }
}

/// Returns a sync crypto system guard, caching the Crypto component on first call.
pub async fn get_cached_crypto_system() -> Result<CryptoSystemGuard<'static>> {
    let crypto = CRYPTO
        .get_or_try_init(|| async {
            let api = get_veilid_api()
                .await
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            api.crypto().map_err(|e| anyhow::anyhow!("{e}"))
        })
        .await?;
    crypto
        .get(VALID_CRYPTO_KINDS[0])
        .ok_or_else(|| anyhow::anyhow!("no supported crypto kind"))
}

/// Returns an async crypto system guard, caching the Crypto component on first call.
pub async fn get_cached_async_crypto_system(
) -> Result<veilid_core::AsyncCryptoSystemGuard<'static>> {
    Ok(get_cached_crypto_system().await?.as_async())
}

/// Resolves the cached sync crypto system.
///
/// Usage: `crypto_system!(cs);` then use `cs.random_nonce()`, etc.
macro_rules! crypto_system {
    ($cs:ident) => {
        let $cs = crate::helpers::encryption::get_cached_crypto_system().await?;
    };
}

pub(crate) use crypto_system;
