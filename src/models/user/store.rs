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
