use std::sync::OnceLock;

use anyhow::{Result, bail};
use bytes::Bytes;
use tokio::sync::Mutex;
use veilid_core::{BareSharedSecret, SharedSecret, VALID_CRYPTO_KINDS};

use crate::{
    config::{self, storage::DEVICE_TABLE},
    helpers::{
        encryption::{decrypt_with_nonce, encrypt_with_nonce},
        store_lock::lock_store,
    },
    veilid::table_store::Table,
};

#[path = "store_cleanup.rs"]
mod cleanup;

pub use cleanup::delete_all_user_data;

pub const USER_TABLE: &str = "oo_users";
pub const USER_TABLE_COLS: u32 = 2;
pub(super) const COL_USER: u32 = 0;
pub(super) const COL_PASSWORD_HASH: u32 = 1;

pub(super) const SESSION_TABLE: &str = "oo_session";
pub(super) const SESSION_COL: u32 = 0;
pub(super) const LAST_ACTIVE_KEY: &[u8] = b"last_active";
const GUEST_THEME_KEY: &[u8] = b"guest_theme";
pub(super) const PIN_ATTEMPTS_PREFIX: &[u8] = b"pin_attempts:";
const PAIRING_ATTEMPTS_PREFIX: &[u8] = b"pairing_attempts:";

fn is_supported_theme(theme: &str) -> bool {
    matches!(theme, "system" | "light" | "dark")
}

pub(super) async fn users_table() -> Result<Table> {
    Table::open(USER_TABLE, USER_TABLE_COLS).await
}

pub(super) async fn session_table() -> Result<Table> {
    Table::open(SESSION_TABLE, 1).await
}

pub async fn load_user_bytes_opt(username: &str) -> Result<Option<Bytes>> {
    users_table()
        .await?
        .load_opt(COL_USER, username.as_bytes())
        .await
}

pub async fn store_user_bytes(username: &str, bytes: &[u8]) -> Result<()> {
    users_table()
        .await?
        .store(COL_USER, username.as_bytes(), bytes)
        .await
}

/// Packs and persists a `User` to local storage.
pub async fn store_user(user: &super::User) -> Result<()> {
    store_user_bytes(user.username(), &user.to_packed_capnp()?).await
}

pub async fn load_password_hash_opt(username: &str) -> Result<Option<Vec<u8>>> {
    let Some(stored) = users_table()
        .await?
        .load_opt(COL_PASSWORD_HASH, username.as_bytes())
        .await?
    else {
        return Ok(None);
    };
    Ok(Some(unwrap_password_hash(&stored).await?))
}

pub async fn store_password_hash(username: &str, password_hash: &[u8]) -> Result<()> {
    let wrapped = wrap_password_hash(password_hash).await?;
    users_table()
        .await?
        .store(COL_PASSWORD_HASH, username.as_bytes(), &wrapped)
        .await
}

/// Atomically writes both the serialized user blob (col 0) and the wrapped
/// password hash (col 1) in a single transaction. Use when both values change
/// together (e.g., password change with active remember-me).
pub async fn store_user_and_password_hash(
    username: &str,
    user_bytes: &[u8],
    password_hash: &[u8],
) -> Result<()> {
    let wrapped = wrap_password_hash(password_hash).await?;
    let key = username.as_bytes();
    users_table()
        .await?
        .store_batch(&[
            (COL_USER, key, user_bytes),
            (COL_PASSWORD_HASH, key, &wrapped),
        ])
        .await
}

pub async fn delete_password_hash(username: &str) -> Result<()> {
    users_table()
        .await?
        .delete(COL_PASSWORD_HASH, username.as_bytes())
        .await
}

pub async fn store_last_active(username: &str) -> Result<()> {
    session_table()
        .await?
        .store(SESSION_COL, LAST_ACTIVE_KEY, username.as_bytes())
        .await
}

pub async fn load_last_active() -> Result<Option<String>> {
    let Some(bytes) = session_table()
        .await?
        .load_opt(SESSION_COL, LAST_ACTIVE_KEY)
        .await?
    else {
        return Ok(None);
    };
    Ok(Some(String::from_utf8(bytes.to_vec())?))
}

pub async fn clear_last_active() -> Result<()> {
    session_table()
        .await?
        .delete(SESSION_COL, LAST_ACTIVE_KEY)
        .await
}

pub async fn load_guest_theme_opt() -> Result<Option<String>> {
    let Some(bytes) = session_table()
        .await?
        .load_opt(SESSION_COL, GUEST_THEME_KEY)
        .await?
    else {
        return Ok(None);
    };
    let theme = std::str::from_utf8(&bytes)?;
    if !is_supported_theme(theme) {
        bail!("unsupported persisted theme value: {theme}");
    }
    Ok(Some(theme.to_owned()))
}

pub async fn store_guest_theme(theme: &str) -> Result<()> {
    if !is_supported_theme(theme) {
        bail!("unsupported theme value: {theme}");
    }
    session_table()
        .await?
        .store(SESSION_COL, GUEST_THEME_KEY, theme.as_bytes())
        .await
}

pub(super) fn pin_key(username: &str) -> Vec<u8> {
    [PIN_ATTEMPTS_PREFIX, username.as_bytes()].concat()
}

fn pairing_attempt_key(payload: &str) -> Vec<u8> {
    use std::hash::{Hash, Hasher};
    let h = {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        payload.hash(&mut hasher);
        hasher.finish()
    };
    let mut key = Vec::with_capacity(PAIRING_ATTEMPTS_PREFIX.len() + 8);
    key.extend_from_slice(PAIRING_ATTEMPTS_PREFIX);
    key.extend_from_slice(&h.to_le_bytes());
    key
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PinAttemptState {
    pub count: u32,
    pub locked_until: u64,
}

impl PinAttemptState {
    const fn is_empty(self) -> bool {
        self.count == 0 && self.locked_until == 0
    }
}

async fn load_attempt_state_by_key(key: &[u8]) -> Result<PinAttemptState> {
    let Some(bytes) = session_table().await?.load_opt(SESSION_COL, key).await? else {
        return Ok(PinAttemptState::default());
    };
    if bytes.len() >= 12 {
        let mut count_bytes = [0u8; 4];
        count_bytes.copy_from_slice(&bytes[..4]);
        let mut until_bytes = [0u8; 8];
        until_bytes.copy_from_slice(&bytes[4..12]);
        return Ok(PinAttemptState {
            count: u32::from_le_bytes(count_bytes),
            locked_until: u64::from_le_bytes(until_bytes),
        });
    }
    if bytes.len() >= 4 {
        let mut count_bytes = [0u8; 4];
        count_bytes.copy_from_slice(&bytes[..4]);
        return Ok(PinAttemptState {
            count: u32::from_le_bytes(count_bytes),
            locked_until: 0,
        });
    }
    Ok(PinAttemptState::default())
}

/// Loads persisted PIN brute-force state for a given username.
pub async fn load_pin_attempt_state(username: &str) -> Result<PinAttemptState> {
    load_attempt_state_by_key(&pin_key(username)).await
}

/// Persists PIN brute-force state for a given username.
pub async fn store_pin_attempt_state(username: &str, state: PinAttemptState) -> Result<()> {
    if state.is_empty() {
        return clear_pin_attempt_state(username).await;
    }
    let mut bytes = Vec::with_capacity(12);
    bytes.extend_from_slice(&state.count.to_le_bytes());
    bytes.extend_from_slice(&state.locked_until.to_le_bytes());
    session_table()
        .await?
        .store(SESSION_COL, &pin_key(username), &bytes)
        .await
}

/// Clears persisted PIN brute-force state for a given username.
pub async fn clear_pin_attempt_state(username: &str) -> Result<()> {
    session_table()
        .await?
        .delete(SESSION_COL, &pin_key(username))
        .await
}

/// Loads pairing brute-force state for a given base64 payload.
pub(super) async fn load_pairing_attempt_state(payload: &str) -> Result<PinAttemptState> {
    load_attempt_state_by_key(&pairing_attempt_key(payload)).await
}

/// Persists pairing brute-force state for a given base64 payload.
pub(super) async fn store_pairing_attempt_state(
    payload: &str,
    state: PinAttemptState,
) -> Result<()> {
    if state.is_empty() {
        return clear_pairing_attempt_state(payload).await;
    }
    let mut bytes = Vec::with_capacity(12);
    bytes.extend_from_slice(&state.count.to_le_bytes());
    bytes.extend_from_slice(&state.locked_until.to_le_bytes());
    session_table()
        .await?
        .store(SESSION_COL, &pairing_attempt_key(payload), &bytes)
        .await
}

/// Clears pairing brute-force state for a given base64 payload.
pub(super) async fn clear_pairing_attempt_state(payload: &str) -> Result<()> {
    session_table()
        .await?
        .delete(SESSION_COL, &pairing_attempt_key(payload))
        .await
}

/// Moves the raw user blob to a quarantine key (`quarantine:{username}`) in the
/// users table so it can be recovered after a future app upgrade. The original
/// user key is left untouched — callers should return `Ok(None)` to skip the
/// incompatible blob.
pub async fn quarantine_user_blob(username: &str, raw: &[u8]) -> Result<()> {
    let qkey = format!("quarantine:{username}");
    users_table()
        .await?
        .store(COL_USER, qkey.as_bytes(), raw)
        .await
}

// ── Device wrap key (remember-me password hash encryption) ─────────────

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
                    <[u8; 4]>::try_from(&kind[..])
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
