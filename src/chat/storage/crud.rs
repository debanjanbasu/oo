use anyhow::{Context, Result};

use crate::{
    storage::{
        background_errors::report_nonfatal,
        migration::{enqueue_stale_rewrite, migrate_and_unpack},
        store_trait::{COL_AUTOMERGE, COL_SNAPSHOT, DUAL_FORMAT_TABLE_COLS},
    },
    user::ctx::UserCtx,
    veilid::table_store::Table,
};

use super::{
    LocalConversation, CONV_TABLE, LOCAL_CONV_SCHEMA_VERSION, LOCAL_CONV_TYPE_NAME,
    codec::{pack_local_conversation, unpack_local_conversation},
};

/// Composes a storage key scoped to the user's identity.
/// Uses `\0` separator since neither identity keys nor manifest keys contain null bytes.
fn storage_key(identity_key: &str, manifest_key: &str) -> Vec<u8> {
    let mut key = Vec::with_capacity(identity_key.len() + 1 + manifest_key.len());
    key.extend_from_slice(identity_key.as_bytes());
    key.push(0);
    key.extend_from_slice(manifest_key.as_bytes());
    key
}

async fn load_with_key(key: &[u8]) -> Result<LocalConversation> {
    let table = Table::open(CONV_TABLE, DUAL_FORMAT_TABLE_COLS).await?;
    if let Some(bytes) = table.load_opt(COL_SNAPSHOT, key).await? {
        let (decoded, version) = migrate_and_unpack(
            LOCAL_CONV_TYPE_NAME,
            LOCAL_CONV_SCHEMA_VERSION,
            &bytes,
            unpack_local_conversation,
        )?;
        if version < LOCAL_CONV_SCHEMA_VERSION || decoded.requires_rewrite {
            enqueue_stale_rewrite(
                CONV_TABLE,
                DUAL_FORMAT_TABLE_COLS,
                COL_SNAPSHOT,
                key.to_vec(),
                pack_local_conversation(&decoded.conversation)?,
                LOCAL_CONV_TYPE_NAME,
            );
        }
        return Ok(decoded.conversation);
    }
    Ok(LocalConversation::default())
}

async fn save_with_key(key: &[u8], conv: &LocalConversation) -> Result<()> {
    save_with_key_owned(key, conv.clone()).await
}

async fn save_with_key_owned(key: &[u8], conv: LocalConversation) -> Result<()> {
    let snapshot =
        crate::helpers::async_utils::spawn_blocking(move || pack_local_conversation(&conv))
            .await??;
    let table = Table::open(CONV_TABLE, DUAL_FORMAT_TABLE_COLS).await?;
    table.store(COL_SNAPSHOT, key, &snapshot).await
}

/// Load a conversation from local storage. Returns `Default` if not found.
/// Resolves the current user's account ID automatically.
///
/// Fast path: reads from Cap'n Proto snapshot (col 0).
pub async fn load(manifest_key: &str) -> Result<LocalConversation> {
    let ctx = UserCtx::try_current().context("Not logged in")?;
    load_with_key(&storage_key(ctx.account_id.as_ref(), manifest_key)).await
}

/// Save a conversation to local storage.
/// Resolves the current user's account ID automatically.
///
/// Writes Cap'n Proto snapshot (col 0) only for fast reads.
pub async fn save(manifest_key: &str, conv: &LocalConversation) -> Result<()> {
    let ctx = UserCtx::try_current().context("Not logged in")?;
    save_with_key(&storage_key(ctx.account_id.as_ref(), manifest_key), conv).await
}

/// Load for a specific account — used by sync queue where the operation's
/// user may differ from the current USER signal.
///
/// Fast path: Cap'n Proto snapshot (col 0).
pub async fn load_for_account(account_id: &str, manifest_key: &str) -> Result<LocalConversation> {
    load_with_key(&storage_key(account_id, manifest_key)).await
}

/// Save for a specific account — used by sync queue.
/// Writes Cap'n Proto snapshot (col 0) only.
pub async fn save_for_account(
    account_id: &str,
    manifest_key: &str,
    conv: &LocalConversation,
) -> Result<()> {
    save_with_key(&storage_key(account_id, manifest_key), conv).await
}

/// Save for a specific account by consuming the conversation value.
/// Useful in merge pipelines where the merged value is already owned.
pub async fn save_for_account_owned(
    account_id: &str,
    manifest_key: &str,
    conv: LocalConversation,
) -> Result<()> {
    save_with_key_owned(&storage_key(account_id, manifest_key), conv).await
}

/// Delete a single conversation for a specific account.
pub async fn delete_for_account(account_id: &str, manifest_key: &str) -> Result<()> {
    let key = storage_key(account_id, manifest_key);
    let table = Table::open(CONV_TABLE, DUAL_FORMAT_TABLE_COLS).await?;
    table.delete(COL_SNAPSHOT, &key).await?;
    // Best-effort clean automerge column as well.
    if let Err(e) = table.delete(COL_AUTOMERGE, &key).await {
        report_nonfatal(
            "chat.local_store",
            "Failed to delete automerge column for conversation",
            e,
        );
    }
    Ok(())
}

/// Delete all conversations for a given account. Scans all keys in the table
/// and removes those prefixed with `{account_id}\0`.
pub async fn delete_all_for_account(account_id: &str) -> Result<()> {
    let table = Table::open(CONV_TABLE, DUAL_FORMAT_TABLE_COLS).await?;
    let raw = table.raw();
    let mut prefix = Vec::with_capacity(account_id.len() + 1);
    prefix.extend_from_slice(account_id.as_bytes());
    prefix.push(0);
    for key in raw.get_keys(0).await? {
        if key.starts_with(&prefix) {
            if let Err(e) = raw.delete(COL_SNAPSHOT, &key).await {
                report_nonfatal(
                    "chat.local_store",
                    "Failed to delete LocalConversation snapshot row",
                    e,
                );
            }
            if let Err(e) = raw.delete(COL_AUTOMERGE, &key).await {
                report_nonfatal(
                    "chat.local_store",
                    "Failed to delete LocalConversation automerge row",
                    e,
                );
            }
        }
    }
    Ok(())
}
