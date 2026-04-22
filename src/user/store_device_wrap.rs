use std::sync::OnceLock;

use anyhow::Result;
use tokio::sync::Mutex;
use veilid_core::{BareSharedSecret, SharedSecret, VALID_CRYPTO_KINDS};

use crate::{
    config,
    helpers::{
        encryption::{decrypt_with_nonce, encrypt_with_nonce},
        store_lock::lock_store,
    },
    veilid::table_store::Table,
};

pub(super) const DEVICE_TABLE: &str = "oo_device";
pub(super) const DEVICE_KEY_KEY: &[u8] = b"device_key";
pub(super) const DEVICE_KEY_KIND_KEY: &[u8] = b"device_key_kind";
pub(super) const DEVICE_ID_KEY: &[u8] = b"device_id";
pub(super) const DEVICE_LABEL_KEY: &[u8] = b"device_label";
pub(super) const DEVICE_WRAP_KEY_LOCK_KEY: &[u8] = b"user.store.device_wrap_key";

/// Process-local cache for the persistent remember-me device wrap key.
///
/// The underlying key still lives in `oo_device`, but wrap/unwrap callers only
/// re-enter `TableDB` on the first use of the current app session. Final-account
/// cleanup clears the cache when it removes the device rows.
static DEVICE_WRAP_KEY: OnceLock<Mutex<Option<SharedSecret>>> = OnceLock::new();

fn cached_device_wrap_key() -> &'static Mutex<Option<SharedSecret>> {
    DEVICE_WRAP_KEY.get_or_init(|| Mutex::new(None))
}

async fn load_cached_device_wrap_key() -> Option<SharedSecret> {
    cached_device_wrap_key().lock().await.clone()
}

pub(super) async fn clear_cached_device_wrap_key() {
    *cached_device_wrap_key().lock().await = None;
}

/// Gets or creates a per-device random 32-byte key for wrapping stored password hashes.
async fn get_or_create_device_key() -> Result<SharedSecret> {
    if let Some(secret) = load_cached_device_wrap_key().await {
        return Ok(secret);
    }

    let _guard = lock_store(DEVICE_WRAP_KEY_LOCK_KEY).await;
    if let Some(secret) = load_cached_device_wrap_key().await {
        return Ok(secret);
    }

    let table = Table::open(DEVICE_TABLE, 1).await?;
    let secret = if let Some(raw) = table.load_opt(0, DEVICE_KEY_KEY).await?
        && raw.len() == config::crypto::KEY_LEN
    {
        let kind = match table.load_opt(0, DEVICE_KEY_KIND_KEY).await? {
            Some(kind) if kind.len() == config::crypto::CRYPTO_KIND_LEN => {
                veilid_core::CryptoKind::new(
                    kind.as_slice()
                        .try_into()
                        .map_err(|_| anyhow::anyhow!("invalid stored device-key kind"))?,
                )
            }
            _ => VALID_CRYPTO_KINDS[0],
        };
        SharedSecret::new(kind, BareSharedSecret::new(&raw))
    } else {
        let cs = crate::helpers::encryption::get_cached_crypto_system().await?;
        let secret = cs.random_shared_secret();
        table
            .store(0, DEVICE_KEY_KEY, &secret.value().bytes())
            .await?;
        table
            .store(0, DEVICE_KEY_KIND_KEY, secret.kind().bytes())
            .await?;
        secret
    };

    let mut cached = cached_device_wrap_key().lock().await;
    if let Some(secret) = cached.clone() {
        return Ok(secret);
    }
    *cached = Some(secret.clone());
    drop(cached);
    Ok(secret)
}

/// AEAD-encrypts a password hash with the device key before persisting.
pub(super) async fn wrap_password_hash(hash: &[u8]) -> Result<Vec<u8>> {
    let device_key = get_or_create_device_key().await?;
    let cs = crate::helpers::encryption::get_cached_crypto_system().await?;
    encrypt_with_nonce(hash, &device_key, &cs)
}

/// AEAD-decrypts a device-wrapped password hash.
pub(super) async fn unwrap_password_hash(wrapped: &[u8]) -> Result<Vec<u8>> {
    let device_key = get_or_create_device_key().await?;
    let cs = crate::helpers::encryption::get_cached_crypto_system().await?;
    decrypt_with_nonce(wrapped, &device_key, &cs)
}
