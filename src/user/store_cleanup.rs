use crate::{
    chat::{contact::ContactList, conversation::ConversationIndex},
    helpers::store_lock::lock_store,
    models::{app_state::AppState, totp::TotpTokenList},
    storage::{
        background_errors::report_nonfatal,
        snapshots,
        store_trait::{CrdtModel, DUAL_FORMAT_TABLE_COLS},
    },
    sync::pending_ops,
    veilid::table_store::{self, Table},
};

use super::device_wrap::{
    DEVICE_ID_KEY, DEVICE_KEY_KEY, DEVICE_KEY_KIND_KEY, DEVICE_LABEL_KEY,
    DEVICE_WRAP_KEY_LOCK_KEY, clear_cached_device_wrap_key,
};
use crate::config::storage::DEVICE_TABLE;
use super::{
    COL_PASSWORD_HASH, COL_USER, LAST_ACTIVE_KEY, SESSION_COL, pin_key, session_table, users_table,
};

/// Account-ID-keyed `CrdtModel` table names for account cleanup.
const ACCOUNT_SCOPED_TABLE_NAMES: [&str; 4] = [
    AppState::TABLE_NAME,
    TotpTokenList::TABLE_NAME,
    ContactList::TABLE_NAME,
    ConversationIndex::TABLE_NAME,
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
    table: &'static str,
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

/// Run an async cleanup operation, reporting non-fatal errors.
async fn cleanup_nonfatal(
    message: &'static str,
    details: impl std::fmt::Display,
    fut: impl std::future::Future<Output = anyhow::Result<()>>,
) {
    if let Err(e) = fut.await {
        report_cleanup_error(message, format!("{details} error={e}"));
    }
}

async fn delete_dual_format_rows_nonfatal(table: &'static str, key: &[u8], account_id: &str) {
    for col in 0..DUAL_FORMAT_TABLE_COLS {
        delete_table_store_row_nonfatal(
            table,
            DUAL_FORMAT_TABLE_COLS,
            col,
            key,
            if col == 0 {
                "Failed to delete CRDT snapshot column during account cleanup"
            } else {
                "Failed to delete CRDT automerge column during account cleanup"
            },
            || format!("table={table} account_id={account_id}"),
        )
        .await;
    }
}

async fn cleanup_account_tables(account_id: &str, akey: &[u8]) {
    for table in ACCOUNT_SCOPED_TABLE_NAMES {
        delete_dual_format_rows_nonfatal(table, akey, account_id).await;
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

    let aid = account_id.to_string();
    cleanup_nonfatal(
        "Failed to delete snapshot rows during account cleanup",
        format_args!("account_id={account_id}"),
        snapshots::delete_all_for_account(akey),
    ).await;
    cleanup_nonfatal(
        "Failed to delete local conversations during account cleanup",
        format_args!("account_id={account_id}"),
        crate::chat::local_store::delete_all_for_account(&aid),
    ).await;
    cleanup_nonfatal(
        "Failed to delete pending invites during account cleanup",
        format_args!("account_id={account_id}"),
        crate::chat::storage::delete_all_pending_invites_for_account(&aid),
    ).await;
    cleanup_nonfatal(
        "Failed to delete training samples during account cleanup",
        format_args!("account_id={account_id}"),
        crate::compression::training_queue::delete_all_for_account(&aid),
    ).await;
}

async fn cleanup_device_rows_if_no_users_remain() {
    match users_table().await {
        Ok(table) => match table.raw().get_keys(COL_USER).await {
            Ok(keys) => {
                if keys.iter().any(|key| !key.starts_with(b"quarantine:")) {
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
