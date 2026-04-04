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

fn pin_key(username: &str) -> Vec<u8> {
    [PIN_ATTEMPTS_PREFIX, username.as_bytes()].concat()
}

/// Loads persisted PIN brute-force attempt count for a given username.
pub async fn load_pin_attempts(username: &str) -> Result<u32> {
    let key = pin_key(username);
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
    table_store::store(SESSION_TABLE, SESSION_TABLE_COLS, SESSION_COL, &pin_key(username), &count.to_le_bytes()).await
}

/// Clears persisted PIN brute-force attempt count for a given username.
pub async fn clear_pin_attempts(username: &str) -> Result<()> {
    table_store::delete(SESSION_TABLE, SESSION_TABLE_COLS, SESSION_COL, &pin_key(username)).await
}

/// Deletes ALL local data for a user across every table store table.
///
/// Tables cleared:
/// - `oo_users` (user blob + password hash) — username-keyed
/// - `oo_session` (last active + PIN attempts) — username-keyed
/// - `oo_app_state` (nav order) — account-ID-keyed
/// - `oo_totp` (TOTP tokens) — account-ID-keyed
/// - `oo_chat_contacts` (contacts) — account-ID-keyed
/// - `oo_chat_conv_idx` (conversation index) — account-ID-keyed
/// - `oo_directory` (username→DHT key mapping) — account-ID-keyed
/// - `oo_conversations` — prefix-scoped, delegated to `chat::local_store`
/// - `oo_learned_samples` — prefix-scoped, delegated to `compression::training_queue`
///
/// Errors are silently ignored (delete cascade) to avoid preventing other tables from being cleaned.
pub async fn delete_all_user_data(username: &str, account_id: &str) {
    let ukey = username.as_bytes();
    let akey = account_id.as_bytes();

    // Username-keyed tables
    let _ = table_store::delete(USER_TABLE, USER_TABLE_COLS, COL_USER, ukey).await;
    let _ = table_store::delete(USER_TABLE, USER_TABLE_COLS, COL_PASSWORD_HASH, ukey).await;
    let _ = table_store::delete(SESSION_TABLE, SESSION_TABLE_COLS, SESSION_COL, LAST_ACTIVE_KEY).await;
    let pk = pin_key(username);
    let _ = table_store::delete(SESSION_TABLE, SESSION_TABLE_COLS, SESSION_COL, &pk).await;

    // Account-ID-keyed tables (identity-scoped)
    for table in [
        "oo_app_state",
        "oo_totp",
        "oo_chat_contacts",
        "oo_chat_conv_idx",
        "oo_directory",
    ] {
        let _ = table_store::delete(table, 1, 0, akey).await;
    }

    // Conversation + training data use prefix-scoped keys — delegate to domain-specific cleaners
    if let Err(e) = crate::chat::local_store::delete_all_for_account(account_id).await {
        let _ = e;
    }
    if let Err(e) = crate::compression::training_queue::delete_all_for_account(account_id).await {
        let _ = e;
    }
}
