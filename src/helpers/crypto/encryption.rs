//! Application-level pepper for password hashing, injected at compile time via
//! the `OO_APP_PEPPER` environment variable.

use anyhow::{Context as _, Result, bail};
use base64::{engine::general_purpose::STANDARD, Engine};
use std::sync::OnceLock;
use tokio::sync::OnceCell;
use veilid_core::{CryptoSystemGuard, Crypto, VALID_CRYPTO_KINDS, VeilidComponentGuard, bytes::Bytes};

use crate::veilid::veilid_core::get_veilid_api;

/// Returns the application pepper bytes, or an error if `OO_APP_PEPPER` was not set at build time.
/// The pepper is expected to be base64-encoded in the environment variable.
pub fn app_pepper() -> Result<&'static [u8]> {
    let pepper = APP_PEPPER.get_or_init(|| {
        option_env!("OO_APP_PEPPER")
            .filter(|s| !s.is_empty())
            .map(str::trim) // Trim whitespace/newlines that might be in the env var
            .and_then(|s| STANDARD.decode(s).ok())
    });
    match pepper {
        Some(p) => Ok(p),
        None => bail!("OO_APP_PEPPER must be set at build time, be a valid base64 string, and not be empty"),
    }
}

/// Hashes a password with the application pepper.
pub async fn hash_password_with_pepper(password: &str) -> Result<String> {
    let cs = get_cached_crypto_system().await?.as_async();
    let pepper = app_pepper()?;
    Ok(cs
        .hash_password(Bytes::copy_from_slice(password.as_bytes()), pepper.into())
        .await?)
}

/// Lazily initialized compile-time pepper for Veilid's `hash_password`.
/// The pepper is stored base64-encoded in the environment and decoded at runtime.
static APP_PEPPER: OnceLock<Option<Vec<u8>>> = OnceLock::new();

/// Cached Crypto component guard (Arc internally, lives for the process).
static CRYPTO: OnceCell<VeilidComponentGuard<'static, Crypto>> = OnceCell::const_new();

/// Returns a sync crypto system guard, caching the Crypto component on first call.
pub async fn get_cached_crypto_system() -> Result<CryptoSystemGuard<'static>> {
    let crypto = CRYPTO
        .get_or_try_init(|| async {
            get_veilid_api().await?.crypto()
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

/// Derives a `SharedSecret` directly from a plaintext password.
///
/// Convenience wrapper combining `hash_password_with_pepper` + `derive_shared_secret`.
pub async fn derive_dht_secret_from_password(password: &str) -> Result<veilid_core::SharedSecret> {
    let cs = get_cached_crypto_system().await?.as_async();
    let pepper = app_pepper()?;
    let hash = cs
        .hash_password(Bytes::copy_from_slice(password.as_bytes()), pepper.into())
        .await?;
    Ok(cs.derive_shared_secret(Bytes::copy_from_slice(hash.as_bytes()), pepper.into()).await?)
}

/// Synchronous crypto system access (for use within `spawn_blocking`).
///
/// Returns a `CryptoSystemGuard` that can be used in blocking contexts
/// where async is not available.
pub fn crypto_system_sync() -> Result<CryptoSystemGuard<'static>> {
    CRYPTO
        .get()
        .and_then(|crypto| crypto.get(VALID_CRYPTO_KINDS[0]))
        .context("crypto system not initialized")
}
