use crate::helpers::encryption::{decrypt_with_nonce, encrypt_with_nonce};
use crate::helpers::sync::background_errors::report_nonfatal;
use crate::veilid::table_store::{self, Table};
use anyhow::Result;
use veilid_core::{BareSharedSecret, SharedSecret, VALID_CRYPTO_KINDS};

pub const USER_TABLE: &str = "oo_users";
pub const USER_TABLE_COLS: u32 = 2;
const COL_USER: u32 = 0;
const COL_PASSWORD_HASH: u32 = 1;

const SESSION_TABLE: &str = "oo_session";
const SESSION_COL: u32 = 0;
const LAST_ACTIVE_KEY: &[u8] = b"last_active";
const PIN_ATTEMPTS_PREFIX: &[u8] = b"pin_attempts:";

async fn users_table() -> Result<Table> {
    Table::open(USER_TABLE, 2).await
}

async fn session_table() -> Result<Table> {
    Table::open(SESSION_TABLE, 1).await
}

const fn key(username: &str) -> &[u8] {
    username.as_bytes()
}

pub async fn load_user_bytes_opt(username: &str) -> Result<Option<Vec<u8>>> {
    users_table().await?.load_opt(COL_USER, key(username)).await
}

pub async fn store_user_bytes(username: &str, bytes: &[u8]) -> Result<()> {
    users_table().await?.store(COL_USER, key(username), bytes).await
}

/// Packs and persists a `User` to local storage.
pub async fn store_user(user: &super::User) -> Result<()> {
    store_user_bytes(user.username(), &user.to_packed_capnp()?).await
}

pub async fn load_password_hash_opt(username: &str) -> Result<Option<Vec<u8>>> {
    let Some(stored) = users_table()
        .await?
        .load_opt(COL_PASSWORD_HASH, key(username))
        .await?
    else {
        return Ok(None);
    };
    // Try to unwrap device-encrypted hash; fall back to raw for legacy (pre-wrap) hashes
    Ok(Some(unwrap_password_hash(&stored).await.unwrap_or(stored)))
}

pub async fn store_password_hash(username: &str, password_hash: &[u8]) -> Result<()> {
    let wrapped = wrap_password_hash(password_hash).await?;
    users_table()
        .await?
        .store(COL_PASSWORD_HASH, key(username), &wrapped)
        .await
}

pub async fn delete_password_hash(username: &str) -> Result<()> {
    users_table()
        .await?
        .delete(COL_PASSWORD_HASH, key(username))
        .await
}

pub async fn store_last_active(username: &str) -> Result<()> {
    session_table()
        .await?
        .store(SESSION_COL, LAST_ACTIVE_KEY, key(username))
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

fn pin_key(username: &str) -> Vec<u8> {
    [PIN_ATTEMPTS_PREFIX, username.as_bytes()].concat()
}

/// Loads persisted PIN brute-force attempt count for a given username.
pub async fn load_pin_attempts(username: &str) -> Result<u32> {
    let key = pin_key(username);
    let Some(bytes) = session_table().await?.load_opt(SESSION_COL, &key).await? else {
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
    session_table()
        .await?
        .store(SESSION_COL, &pin_key(username), &count.to_le_bytes())
        .await
}

/// Clears persisted PIN brute-force attempt count for a given username.
pub async fn clear_pin_attempts(username: &str) -> Result<()> {
    session_table()
        .await?
        .delete(SESSION_COL, &pin_key(username))
        .await
}

/// `CrdtModel` IDs whose tables are account-ID-keyed.
/// Table name = `oo_{id}`. Keep in sync with `CrdtModel` implementations.
const CRDT_MODEL_IDS: &[&str] = &["app_state", "totp", "contacts", "conversations"];

/// Number of columns per `CrdtModel` table (snapshot + automerge).
const CRDT_TABLE_COLS: u32 = 2;

/// Deletes ALL local data for a user across every table store table.
///
/// Tables cleared:
/// - `oo_users` (user blob + password hash) — username-keyed
/// - `oo_session` (last active + PIN attempts) — username-keyed
/// - `oo_app_state` (nav order, 2-col) — account-ID-keyed
/// - `oo_{id}` for each `CrdtModel` (2-col: snapshot + automerge) — account-ID-keyed
/// - `oo_directory` (username→DHT key mapping, 1-col) — account-ID-keyed
/// - `oo_conversations` — prefix-scoped, delegated to `chat::local_store`
/// - `oo_learned_samples` — prefix-scoped, delegated to `compression::training_queue`
///
/// Errors are silently ignored (delete cascade) to avoid preventing other tables from being cleaned.
pub async fn delete_all_user_data(username: &str, account_id: &str) {
    let ukey = username.as_bytes();
    let akey = account_id.as_bytes();

    // Username-keyed tables
    match users_table().await {
        Ok(t) => {
            if let Err(e) = t.delete(COL_USER, ukey).await {
                report_nonfatal(
                    "models.user.store",
                    "Failed to delete user row during account cleanup",
                    format!("username={username} error={e}"),
                );
            }
            if let Err(e) = t.delete(COL_PASSWORD_HASH, ukey).await {
                report_nonfatal(
                    "models.user.store",
                    "Failed to delete password-hash row during account cleanup",
                    format!("username={username} error={e}"),
                );
            }
        }
        Err(e) => {
            report_nonfatal(
                "models.user.store",
                "Failed to open users table during account cleanup",
                format!("username={username} error={e}"),
            );
        }
    }
    match session_table().await {
        Ok(t) => {
            if let Err(e) = t.delete(SESSION_COL, LAST_ACTIVE_KEY).await {
                report_nonfatal(
                    "models.user.store",
                    "Failed to delete last-active row during account cleanup",
                    format!("username={username} error={e}"),
                );
            }
            let pk = pin_key(username);
            if let Err(e) = t.delete(SESSION_COL, &pk).await {
                report_nonfatal(
                    "models.user.store",
                    "Failed to delete pin-attempt row during account cleanup",
                    format!("username={username} error={e}"),
                );
            }
        }
        Err(e) => {
            report_nonfatal(
                "models.user.store",
                "Failed to open session table during account cleanup",
                format!("username={username} error={e}"),
            );
        }
    }

    // CrdtModel tables (dual-column: snapshot + automerge)
    for id in CRDT_MODEL_IDS {
        let table = format!("oo_{id}");
        if let Err(e) = table_store::delete(&table, CRDT_TABLE_COLS, 0, akey).await {
            report_nonfatal(
                "models.user.store",
                "Failed to delete CRDT snapshot column during account cleanup",
                format!("table={table} account_id={account_id} error={e}"),
            );
        }
        if let Err(e) = table_store::delete(&table, CRDT_TABLE_COLS, 1, akey).await {
            report_nonfatal(
                "models.user.store",
                "Failed to delete CRDT automerge column during account cleanup",
                format!("table={table} account_id={account_id} error={e}"),
            );
        }
    }

    // directory uses 1 column and is not a CrdtModel
    if let Err(e) = table_store::delete("oo_directory", 1, 0, akey).await {
        report_nonfatal(
            "models.user.store",
            "Failed to delete directory row during account cleanup",
            format!("account_id={account_id} error={e}"),
        );
    }

    // Conversation + training data use prefix-scoped keys — delegate to domain-specific cleaners
    if let Err(e) = crate::chat::local_store::delete_all_for_account(account_id).await {
        report_nonfatal(
            "models.user.store",
            "Failed to delete local conversations during account cleanup",
            format!("account_id={account_id} error={e}"),
        );
    }
    if let Err(e) = crate::compression::training_queue::delete_all_for_account(account_id).await {
        report_nonfatal(
            "models.user.store",
            "Failed to delete training samples during account cleanup",
            format!("account_id={account_id} error={e}"),
        );
    }
}

// ── Device key for remember-me credential wrapping ──────────────────

const DEVICE_TABLE: &str = "oo_device";
const DEVICE_KEY_KEY: &[u8] = b"device_key";

/// Gets or creates a per-device random 32-byte key for wrapping stored password hashes.
async fn get_or_create_device_key() -> Result<SharedSecret> {
    let table = Table::open(DEVICE_TABLE, 1).await?;
    if let Some(raw) = table.load_opt(0, DEVICE_KEY_KEY).await?
        && raw.len() == 32
    {
        return Ok(SharedSecret::new(
            VALID_CRYPTO_KINDS[0],
            BareSharedSecret::new(&raw),
        ));
    }
    let cs = crate::helpers::encryption::get_cached_crypto_system().await?;
    let secret = cs.random_shared_secret();
    table.store(0, DEVICE_KEY_KEY, &secret.value().bytes()).await?;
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
