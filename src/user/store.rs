use anyhow::{Result, bail};

use crate::veilid::table_store::Table;

#[path = "store_cleanup.rs"]
mod cleanup;
#[path = "store_device_wrap.rs"]
mod device_wrap;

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

fn is_supported_theme(theme: &str) -> bool {
    matches!(theme, "system" | "light" | "dark")
}

pub(super) async fn users_table() -> Result<Table> {
    Table::open(USER_TABLE, USER_TABLE_COLS).await
}

pub(super) async fn session_table() -> Result<Table> {
    Table::open(SESSION_TABLE, 1).await
}

pub async fn load_user_bytes_opt(username: &str) -> Result<Option<Vec<u8>>> {
    users_table()
        .await?
        .load_opt(COL_USER, username.as_bytes())
        .await
        .map(|opt| opt.map(|b| b.to_vec()))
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
    Ok(Some(device_wrap::unwrap_password_hash(&stored).await?))
}

pub async fn store_password_hash(username: &str, password_hash: &[u8]) -> Result<()> {
    let wrapped = device_wrap::wrap_password_hash(password_hash).await?;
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
    let theme = String::from_utf8(bytes.to_vec())?;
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

pub(super) fn pin_key(username: &str) -> Vec<u8> {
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
