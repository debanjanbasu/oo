use std::sync::OnceLock;

use crate::{
    chat::{contact::ContactList, conversation::ConversationIndex},
    config,
    helpers::{
        encryption::{decrypt_with_nonce, encrypt_with_nonce},
        store_lock::lock_store,
    },
    models::{app_state::AppState, totp::TotpTokenList},
    storage::{
        background_errors::report_nonfatal,
        snapshots,
        store_trait::{CrdtModel, DUAL_FORMAT_TABLE_COLS},
    },
    sync::pending_ops,
    veilid::table_store::{self, Table},
};
use anyhow::{Result, bail};
use tokio::sync::Mutex;
use veilid_core::{BareSharedSecret, SharedSecret, VALID_CRYPTO_KINDS};

pub const USER_TABLE: &str = "oo_users";
pub const USER_TABLE_COLS: u32 = 2;
const COL_USER: u32 = 0;
const COL_PASSWORD_HASH: u32 = 1;

const SESSION_TABLE: &str = "oo_session";
const SESSION_COL: u32 = 0;
const LAST_ACTIVE_KEY: &[u8] = b"last_active";
const GUEST_THEME_KEY: &[u8] = b"guest_theme";
const PIN_ATTEMPTS_PREFIX: &[u8] = b"pin_attempts:";

fn is_supported_theme(theme: &str) -> bool {
    matches!(theme, "system" | "light" | "dark")
}

async fn users_table() -> Result<Table> {
    Table::open(USER_TABLE, 2).await
}

async fn session_table() -> Result<Table> {
    Table::open(SESSION_TABLE, 1).await
}

pub async fn load_user_bytes_opt(username: &str) -> Result<Option<Vec<u8>>> {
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
    Ok(Some(String::from_utf8(bytes)?))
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
    let theme = String::from_utf8(bytes)?;
    if !is_supported_theme(&theme) {
        bail!("unsupported persisted theme value: {theme}");
    }
    Ok(Some(theme))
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

fn pin_key(username: &str) -> Vec<u8> {
    [PIN_ATTEMPTS_PREFIX, username.as_bytes()].concat()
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

/// Loads persisted PIN brute-force state for a given username.
pub async fn load_pin_attempt_state(username: &str) -> Result<PinAttemptState> {
    let key = pin_key(username);
    let Some(bytes) = session_table().await?.load_opt(SESSION_COL, &key).await? else {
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

/// Account-ID-keyed `CrdtModel` tables.
///
/// IDs derive from the canonical `CrdtModel::ID` impls so account cleanup does
/// not maintain a second string registry.
const ACCOUNT_SCOPED_CRDT_MODEL_IDS: [&str; 4] = [
    AppState::ID,
    TotpTokenList::ID,
    ContactList::ID,
    ConversationIndex::ID,
];

const STORE_CTX: &str = "models.user.store";

fn report_cleanup_error(message: &'static str, details: String) {
    report_nonfatal(STORE_CTX, message, details);
}

async fn delete_table_row_nonfatal(
    table: &Table,
    col: u32,
    key: &[u8],
    message: &'static str,
    details: impl FnOnce() -> String,
) {
    if let Err(e) = table.delete(col, key).await {
        report_cleanup_error(message, format!("{} error={e}", details()));
    }
}

async fn delete_table_store_row_nonfatal(
    table: &str,
    cols: u32,
    col: u32,
    key: &[u8],
    message: &'static str,
    details: impl FnOnce() -> String,
) {
    if let Err(e) = table_store::delete(table, cols, col, key).await {
        report_cleanup_error(message, format!("{} error={e}", details()));
    }
}

async fn cleanup_username_tables(username: &str, ukey: &[u8]) {
    match users_table().await {
        Ok(table) => {
            delete_table_row_nonfatal(
                &table,
                COL_USER,
                ukey,
                "Failed to delete user row during account cleanup",
                || format!("username={username}"),
            )
            .await;
            delete_table_row_nonfatal(
                &table,
                COL_PASSWORD_HASH,
                ukey,
                "Failed to delete password-hash row during account cleanup",
                || format!("username={username}"),
            )
            .await;
        }
        Err(e) => report_cleanup_error(
            "Failed to open users table during account cleanup",
            format!("username={username} error={e}"),
        ),
    }

    match session_table().await {
        Ok(table) => {
            match table.load_opt(SESSION_COL, LAST_ACTIVE_KEY).await {
                Ok(Some(active_user)) if active_user == ukey => {
                    delete_table_row_nonfatal(
                        &table,
                        SESSION_COL,
                        LAST_ACTIVE_KEY,
                        "Failed to delete last-active row during account cleanup",
                        || format!("username={username}"),
                    )
                    .await;
                }
                Ok(_) => {}
                Err(e) => report_cleanup_error(
                    "Failed to read last-active row during account cleanup",
                    format!("username={username} error={e}"),
                ),
            }
            let pin_attempt_key = pin_key(username);
            delete_table_row_nonfatal(
                &table,
                SESSION_COL,
                &pin_attempt_key,
                "Failed to delete pin-attempt row during account cleanup",
                || format!("username={username}"),
            )
            .await;
        }
        Err(e) => report_cleanup_error(
            "Failed to open session table during account cleanup",
            format!("username={username} error={e}"),
        ),
    }
}

async fn cleanup_account_tables(account_id: &str, akey: &[u8]) {
    for id in ACCOUNT_SCOPED_CRDT_MODEL_IDS {
        let table = format!("oo_{id}");
        delete_table_store_row_nonfatal(
            &table,
            DUAL_FORMAT_TABLE_COLS,
            0,
            akey,
            "Failed to delete CRDT snapshot column during account cleanup",
            || format!("table={table} account_id={account_id}"),
        )
        .await;
        delete_table_store_row_nonfatal(
            &table,
            DUAL_FORMAT_TABLE_COLS,
            1,
            akey,
            "Failed to delete CRDT automerge column during account cleanup",
            || format!("table={table} account_id={account_id}"),
        )
        .await;
    }

    delete_table_store_row_nonfatal(
        "oo_directory",
        1,
        0,
        akey,
        "Failed to delete directory row during account cleanup",
        || format!("account_id={account_id}"),
    )
    .await;

    if let Err(e) = snapshots::delete_all_for_account(akey).await {
        report_cleanup_error(
            "Failed to delete snapshot rows during account cleanup",
            format!("account_id={account_id} error={e}"),
        );
    }
    if let Err(e) = crate::chat::local_store::delete_all_for_account(account_id).await {
        report_cleanup_error(
            "Failed to delete local conversations during account cleanup",
            format!("account_id={account_id} error={e}"),
        );
    }
    if let Err(e) = crate::chat::storage::delete_all_pending_invites_for_account(account_id).await {
        report_cleanup_error(
            "Failed to delete pending invites during account cleanup",
            format!("account_id={account_id} error={e}"),
        );
    }
    if let Err(e) = crate::compression::training_queue::delete_all_for_account(account_id).await {
        report_cleanup_error(
            "Failed to delete training samples during account cleanup",
            format!("account_id={account_id} error={e}"),
        );
    }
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

fn is_live_user_key(key: &[u8]) -> bool {
    !key.starts_with(b"quarantine:")
}

async fn cleanup_device_rows_if_no_users_remain() {
    match users_table().await {
        Ok(table) => match table.raw().get_keys(COL_USER).await {
            Ok(keys) => {
                if keys.iter().any(|key| is_live_user_key(key)) {
                    return;
                }
                match Table::open(DEVICE_TABLE, 1).await {
                    Ok(device_table) => {
                        let _guard = lock_store(DEVICE_WRAP_KEY_LOCK_KEY).await;
                        for key in [
                            DEVICE_KEY_KEY,
                            DEVICE_KEY_KIND_KEY,
                            DEVICE_ID_KEY,
                            DEVICE_LABEL_KEY,
                        ] {
                            delete_table_row_nonfatal(
                                &device_table,
                                0,
                                key,
                                "Failed to delete device row during final account cleanup",
                                || format!("key={}", String::from_utf8_lossy(key)),
                            )
                            .await;
                        }
                        clear_cached_device_wrap_key().await;
                    }
                    Err(e) => report_cleanup_error(
                        "Failed to open device table during final account cleanup",
                        format!("error={e}"),
                    ),
                }
            }
            Err(e) => report_cleanup_error(
                "Failed to inspect remaining users during account cleanup",
                format!("error={e}"),
            ),
        },
        Err(e) => report_cleanup_error(
            "Failed to open users table while checking remaining accounts",
            format!("error={e}"),
        ),
    }
}

/// Deletes ALL local data for a user across every table store table.
///
/// Tables cleared:
/// - `oo_users` (user blob + password hash) — username-keyed
/// - `oo_session` (last active + PIN attempts) — username-keyed
/// - `oo_pending_ops` (pending + dead-letter columns) — username-keyed cleanup of queued sync work
/// - `oo_snapshots` — account-ID keyed archived CRDT snapshots
/// - `oo_app_state` (nav order, 2-col) — account-ID-keyed
/// - `oo_{id}` for each `CrdtModel` (2-col: snapshot + automerge) — account-ID-keyed
/// - `oo_directory` (username→DHT key mapping, 1-col) — account-ID-keyed
/// - `oo_conversations` — prefix-scoped, delegated to `chat::local_store`
/// - `oo_learned_samples` — prefix-scoped, delegated to `compression::training_queue`
/// - `oo_device` — cleared only when the deleted account was the final local account on the device
///
/// Errors are silently ignored (delete cascade) to avoid preventing other tables from being cleaned.
pub async fn delete_all_user_data(username: &str, account_id: &str) {
    let ukey = username.as_bytes();
    let akey = account_id.as_bytes();
    cleanup_username_tables(username, ukey).await;
    if let Err(e) = pending_ops::delete_all_for_user(username).await {
        report_cleanup_error(
            "Failed to delete pending-queue rows during account cleanup",
            format!("username={username} error={e}"),
        );
    }
    cleanup_account_tables(account_id, akey).await;
    cleanup_device_rows_if_no_users_remain().await;
}

// ── Device key for remember-me credential wrapping ──────────────────

const DEVICE_TABLE: &str = "oo_device";
const DEVICE_KEY_KEY: &[u8] = b"device_key";
const DEVICE_KEY_KIND_KEY: &[u8] = b"device_key_kind";
const DEVICE_ID_KEY: &[u8] = b"device_id";
const DEVICE_LABEL_KEY: &[u8] = b"device_label";
const DEVICE_WRAP_KEY_LOCK_KEY: &[u8] = b"user.store.device_wrap_key";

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

async fn clear_cached_device_wrap_key() {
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
async fn wrap_password_hash(hash: &[u8]) -> Result<Vec<u8>> {
    let device_key = get_or_create_device_key().await?;
    let cs = crate::helpers::encryption::get_cached_crypto_system().await?;
    encrypt_with_nonce(hash, &device_key, &cs)
}

/// AEAD-decrypts a device-wrapped password hash.
async fn unwrap_password_hash(wrapped: &[u8]) -> Result<Vec<u8>> {
    let device_key = get_or_create_device_key().await?;
    let cs = crate::helpers::encryption::get_cached_crypto_system().await?;
    decrypt_with_nonce(wrapped, &device_key, &cs)
}
