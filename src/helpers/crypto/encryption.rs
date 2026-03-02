//! Application-level pepper for password hashing, injected at compile time via
//! the `OO_APP_PEPPER` environment variable.

use anyhow::{Result, bail};
use std::sync::OnceLock;
use veilid_core::{CryptoSystemGuard, Crypto, VALID_CRYPTO_KINDS, VeilidComponentGuard};

use crate::veilid::veilid_core::get_veilid_api;

/// Lazily initialized compile-time pepper for Veilid's `hash_password`.
static APP_PEPPER: OnceLock<Option<&'static [u8]>> = OnceLock::new();

/// Cached Crypto component guard (Arc internally, lives for the process).
static CRYPTO: tokio::sync::OnceCell<VeilidComponentGuard<'static, Crypto>> =
    tokio::sync::OnceCell::const_new();

/// Returns the application pepper bytes, or an error if `OO_APP_PEPPER` was not set at build time.
pub fn app_pepper() -> Result<&'static [u8]> {
    let pepper = APP_PEPPER.get_or_init(|| {
        option_env!("OO_APP_PEPPER")
            .filter(|s| !s.is_empty())
            .map(str::as_bytes)
    });
    match pepper {
        Some(p) => Ok(p),
        None => bail!("OO_APP_PEPPER must be set at build time and not be empty"),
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
