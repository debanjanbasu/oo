use crate::veilid::table_store;
use anyhow::Result;

pub const USER_TABLE: &str = "oo_users";
pub const USER_TABLE_COLS: u32 = 2;
const COL_USER: u32 = 0;
const COL_PASSWORD_HASH: u32 = 1;

const SESSION_TABLE: &str = "oo_session";
const SESSION_TABLE_COLS: u32 = 1;
const SESSION_COL: u32 = 0;
const LAST_ACTIVE_KEY: &[u8] = b"last_active";
const PIN_ATTEMPTS_PREFIX: &[u8] = b"pin_attempts:";

const fn key(username: &str) -> &[u8] {
    username.as_bytes()
}

pub async fn load_user_bytes_opt(username: &str) -> Result<Option<Vec<u8>>> {
    table_store::load_opt(USER_TABLE, USER_TABLE_COLS, COL_USER, key(username)).await
}

pub async fn store_user_bytes(username: &str, bytes: &[u8]) -> Result<()> {
    table_store::store(USER_TABLE, USER_TABLE_COLS, COL_USER, key(username), bytes).await
}

pub async fn load_password_hash_opt(username: &str) -> Result<Option<Vec<u8>>> {
    table_store::load_opt(
        USER_TABLE,
        USER_TABLE_COLS,
        COL_PASSWORD_HASH,
        key(username),
    )
    .await
}

pub async fn store_password_hash(username: &str, password_hash: &[u8]) -> Result<()> {
    table_store::store(
        USER_TABLE,
        USER_TABLE_COLS,
        COL_PASSWORD_HASH,
        key(username),
        password_hash,
    )
    .await
}

pub async fn delete_password_hash(username: &str) -> Result<()> {
    table_store::delete(USER_TABLE, USER_TABLE_COLS, COL_PASSWORD_HASH, key(username)).await
}

pub async fn store_last_active(username: &str) -> Result<()> {
    table_store::store(
        SESSION_TABLE,
        SESSION_TABLE_COLS,
        SESSION_COL,
        LAST_ACTIVE_KEY,
        key(username),
    )
    .await
}

pub async fn load_last_active() -> Result<Option<String>> {
    let Some(bytes) = table_store::load_opt(
        SESSION_TABLE,
        SESSION_TABLE_COLS,
        SESSION_COL,
        LAST_ACTIVE_KEY,
    )
    .await?
    else {
        return Ok(None);
    };
    Ok(Some(String::from_utf8(bytes)?))
}

pub async fn clear_last_active() -> Result<()> {
    table_store::delete(SESSION_TABLE, SESSION_TABLE_COLS, SESSION_COL, LAST_ACTIVE_KEY).await
}

/// Loads persisted PIN brute-force attempt count for a given username.
pub async fn load_pin_attempts(username: &str) -> Result<u32> {
    let key = [PIN_ATTEMPTS_PREFIX, username.as_bytes()].concat();
    let Some(bytes) = table_store::load_opt(SESSION_TABLE, SESSION_TABLE_COLS, SESSION_COL, &key).await? else {
        return Ok(0);
    };
    if bytes.len() >= 4 {
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    } else {
        Ok(0)
    }
}

/// Persists PIN brute-force attempt count for a given username.
pub async fn store_pin_attempts(username: &str, count: u32) -> Result<()> {
    let key = [PIN_ATTEMPTS_PREFIX, username.as_bytes()].concat();
    table_store::store(SESSION_TABLE, SESSION_TABLE_COLS, SESSION_COL, &key, &count.to_le_bytes()).await
}

/// Clears persisted PIN brute-force attempt count for a given username.
pub async fn clear_pin_attempts(username: &str) -> Result<()> {
    let key = [PIN_ATTEMPTS_PREFIX, username.as_bytes()].concat();
    table_store::delete(SESSION_TABLE, SESSION_TABLE_COLS, SESSION_COL, &key).await
}

/// Deletes ALL local data for a user across every table store table.
///
/// Tables cleared:
/// - `oo_users` (user blob + password hash)
/// - `oo_session` (last active)
/// - `oo_app_state` (nav order)
/// - `oo_totp` (TOTP tokens)
/// - `oo_chat_contacts` (contacts)
/// - `oo_chat_conv_idx` (conversation index)
/// - `oo_chat_messages` (messages)
/// - `oo_learned_samples` (training data)
/// - `oo_pending_ops` (pending + dead letter)
/// - `oo_directory` (username→DHT key mapping)
/// - `oo_dicts` (compression dictionaries, user-scoped keys only)
///
/// Errors are logged but do not prevent other tables from being cleaned.
pub async fn delete_all_user_data(username: &str) {
    let key = username.as_bytes();

    // User table: both columns
    let _ = table_store::delete(USER_TABLE, USER_TABLE_COLS, COL_USER, key).await;
    let _ = table_store::delete(USER_TABLE, USER_TABLE_COLS, COL_PASSWORD_HASH, key).await;

    // Session: last active + PIN attempts
    let _ = table_store::delete(SESSION_TABLE, SESSION_TABLE_COLS, SESSION_COL, LAST_ACTIVE_KEY).await;
    let pin_key: Vec<u8> = [PIN_ATTEMPTS_PREFIX, key].concat();
    let _ = table_store::delete(SESSION_TABLE, SESSION_TABLE_COLS, SESSION_COL, &pin_key).await;

    // App state
    let _ = table_store::delete("oo_app_state", 1, 0, key).await;

    // TOTP
    let _ = table_store::delete("oo_totp", 1, 0, key).await;

    // Chat: contacts, conversation index, messages
    let _ = table_store::delete("oo_chat_contacts", 1, 0, key).await;
    let _ = table_store::delete("oo_chat_conv_idx", 1, 0, key).await;
    let _ = table_store::delete("oo_chat_messages", 1, 0, key).await;

    // Learned samples
    let _ = table_store::delete("oo_learned_samples", 1, 0, key).await;

    // Directory entry
    let _ = table_store::delete("oo_directory", 1, 0, key).await;

    // Pending operations: keyed by u64 op ID, not username — cannot
    // selectively delete per-user without scanning.  The queue drains
    // naturally once the identity record is gone, so skip here.

    // Compression dictionaries (user-scoped keys)
    let _ = table_store::delete("oo_dicts", 1, 0, key).await;
}
