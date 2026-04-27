//! Application-level pepper for password hashing, injected at compile time via
//! the `OO_APP_PEPPER` environment variable.

use anyhow::{Context as _, Result, bail};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::sync::OnceLock;
use tokio::sync::OnceCell;
use veilid_core::{
    Crypto, CryptoSystemGuard, Nonce, SharedSecret, VALID_CRYPTO_KINDS, VeilidAPI,
    VeilidComponentGuard,
};
use zeroize::Zeroizing;

use crate::{
    config,
    veilid::core::{ensure_local_api, parse_record_key},
};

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
        None => bail!(
            "OO_APP_PEPPER must be set at build time, be a valid base64 string, and not be empty"
        ),
    }
}

/// Hashes a password with the application pepper.
pub async fn hash_password_with_pepper(password: &str) -> Result<String> {
    // Ensure crypto cache is warm before entering blocking context
    drop(get_cached_crypto_system().await?);
    let pepper = Zeroizing::new(app_pepper()?.to_vec());
    let password = Zeroizing::new(password.as_bytes().to_vec());
    // Argon2 is intentionally slow — offload to background thread
    crate::helpers::async_utils::spawn_blocking(move || {
        let cs = crypto_system_sync()?;
        Ok(cs.hash_password(password.as_slice(), pepper.as_slice())?)
    })
    .await?
}

/// Lazily initialized compile-time pepper for Veilid's `hash_password`.
/// The pepper is stored base64-encoded in the environment and decoded at runtime.
static APP_PEPPER: OnceLock<Option<Vec<u8>>> = OnceLock::new();

/// Cached API handle — kept in a static so the `VeilidComponentGuard` borrows
/// have a stable `'static` reference. This is a separate cache from the main
/// `VEILID_API` Mutex; crypto operations survive a Veilid restart because the
/// `Crypto` subsystem is independent of network state.
static CRYPTO_API: OnceCell<VeilidAPI> = OnceCell::const_new();

/// Cached Crypto component guard (Arc internally, lives for the process).
static CRYPTO: OnceCell<VeilidComponentGuard<'static, Crypto>> = OnceCell::const_new();

/// Returns a sync crypto system guard, caching the Crypto component on first call.
pub async fn get_cached_crypto_system() -> Result<CryptoSystemGuard<'static>> {
    // Ensure the API handle is cached first (provides the 'static lifetime).
    CRYPTO_API
        .get_or_try_init(|| async { Ok::<_, anyhow::Error>(ensure_local_api().await?) })
        .await?;

    let crypto = CRYPTO
        .get_or_try_init(|| async {
            let api = CRYPTO_API.get().context("crypto API not initialized")?;
            Ok::<_, anyhow::Error>(api.crypto()?)
        })
        .await?;
    crypto
        .get(VALID_CRYPTO_KINDS[0])
        .ok_or_else(|| anyhow::anyhow!("no supported crypto kind"))
}

/// Returns an async crypto system guard, caching the Crypto component on first call.
pub async fn get_cached_async_crypto_system() -> Result<veilid_core::AsyncCryptoSystemGuard<'static>>
{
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

/// Derives a `SharedSecret` from an already-computed Argon2 hash.
///
/// Use this when you already have `hash_password_with_pepper` output to avoid
/// running Argon2 a second time.
pub async fn derive_dht_secret_from_hash(hash: &str) -> Result<veilid_core::SharedSecret> {
    drop(get_cached_crypto_system().await?);
    let pepper = Zeroizing::new(app_pepper()?.to_vec());
    let hash = Zeroizing::new(hash.as_bytes().to_vec());
    crate::helpers::async_utils::spawn_blocking(move || {
        let cs = crypto_system_sync()?;
        Ok(cs.derive_shared_secret(hash.as_slice(), pepper.as_slice())?)
    })
    .await?
}

/// Derives a `SharedSecret` directly from a plaintext password.
///
/// Convenience wrapper combining `hash_password_with_pepper` + `derive_shared_secret`.
pub async fn derive_dht_secret_from_password(password: &str) -> Result<veilid_core::SharedSecret> {
    drop(get_cached_crypto_system().await?);
    let pepper = Zeroizing::new(app_pepper()?.to_vec());
    let password = Zeroizing::new(password.as_bytes().to_vec());
    crate::helpers::async_utils::spawn_blocking(move || {
        let cs = crypto_system_sync()?;
        let hash = cs.hash_password(password.as_slice(), pepper.as_slice())?;
        Ok(cs.derive_shared_secret(hash.as_bytes(), pepper.as_slice())?)
    })
    .await?
}

/// Derives a shared secret for a conversation via DH key exchange.
///
/// Both participants compute the same secret:
/// `compute_dh(alice_public, bob_secret) == compute_dh(bob_public, alice_secret)`
///
/// The `their_identity_key` is the other participant's DHT record key,
/// which encodes their public key.
pub fn derive_conversation_secret(
    my_keypair: &veilid_core::KeyPair,
    their_identity_key: &str,
) -> Result<veilid_core::SharedSecret> {
    let cs = crypto_system_sync()?;
    let their_record_key = parse_record_key(their_identity_key)
        .map_err(|e| anyhow::anyhow!("invalid identity key: {e}"))?;
    let their_public = veilid_core::PublicKey::new(
        their_record_key.kind(),
        veilid_core::BarePublicKey::new(their_record_key.ref_value().ref_key().as_ref()),
    );
    cs.compute_dh(&their_public, &my_keypair.secret())
        .context("DH key exchange failed")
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

/// Encrypts payload with AEAD and prefixes nonce bytes.
pub fn encrypt_with_nonce(
    payload: &[u8],
    secret: &SharedSecret,
    crypto: &CryptoSystemGuard<'_>,
) -> Result<Vec<u8>> {
    let nonce = crypto.random_nonce();
    let encrypted = crypto
        .encrypt_aead(payload, &nonce, secret, None)
        .context("AEAD encryption failed")?;
    let nonce_bytes = nonce.bytes();
    let mut out = Vec::with_capacity(nonce_bytes.len() + encrypted.len());
    out.extend_from_slice(&nonce_bytes);
    out.extend(encrypted);
    Ok(out)
}

/// Decrypts AEAD payload encoded as `[nonce || ciphertext]`.
pub fn decrypt_with_nonce(
    payload: &[u8],
    secret: &SharedSecret,
    crypto: &CryptoSystemGuard<'_>,
) -> Result<Vec<u8>> {
    let nonce_len = crypto.nonce_length();
    if payload.len() < nonce_len {
        bail!("ciphertext too short for nonce");
    }
    let nonce = Nonce::new(&payload[..nonce_len]);
    crypto
        .decrypt_aead(&payload[nonce_len..], &nonce, secret, None)
        .context("AEAD decryption failed")
}

/// Generates a random conversation key for encrypting all conversation data.
pub async fn generate_conversation_key() -> Result<veilid_core::SharedSecret> {
    let cs = get_cached_crypto_system().await?;
    Ok(cs.random_shared_secret())
}

/// Wraps (AEAD-encrypts) a conversation key for a specific member.
///
/// Uses DH key exchange to derive a shared secret between `my_keypair` and
/// the member identified by `their_identity_key`, then encrypts the
/// conversation key bytes with that DH secret.
pub async fn wrap_conversation_key(
    conv_key: &veilid_core::SharedSecret,
    my_keypair: &veilid_core::KeyPair,
    their_identity_key: &str,
) -> Result<Vec<u8>> {
    let dh_secret = derive_conversation_secret(my_keypair, their_identity_key)?;
    let cs = get_cached_crypto_system().await?;
    encrypt_with_nonce(&conv_key.value().bytes(), &dh_secret, &cs)
        .context("failed to wrap conversation key")
}

/// Unwraps (AEAD-decrypts) a conversation key wrapped for this member.
///
/// Uses DH key exchange to derive the same shared secret that was used
/// during wrapping, then decrypts the conversation key bytes.
pub async fn unwrap_conversation_key(
    wrapped: &[u8],
    my_keypair: &veilid_core::KeyPair,
    owner_identity_key: &str,
) -> Result<veilid_core::SharedSecret> {
    let dh_secret = derive_conversation_secret(my_keypair, owner_identity_key)?;
    let cs = get_cached_crypto_system().await?;
    let decrypted = decrypt_with_nonce(wrapped, &dh_secret, &cs)
        .context("failed to unwrap conversation key")?;
    if decrypted.len() != config::crypto::KEY_LEN {
        bail!("unwrapped key has invalid length");
    }
    Ok(veilid_core::SharedSecret::new(
        veilid_core::VALID_CRYPTO_KINDS[0],
        veilid_core::BareSharedSecret::new(&decrypted),
    ))
}
