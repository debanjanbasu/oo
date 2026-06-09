use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex, PoisonError},
};

use anyhow::{Context, Result};

use crate::{
    storage::{
        migration::{enqueue_stale_rewrite, migrate_and_unpack},
        store_trait::{COL_AUTOMERGE, COL_SNAPSHOT, DUAL_FORMAT_TABLE_COLS},
    },
    user::ctx::UserCtx,
    veilid::table_store::Table,
};

use super::{
    CONV_TABLE, LOCAL_CONV_SCHEMA_VERSION, LOCAL_CONV_TYPE_NAME, LocalConversation,
    codec::{SubModelCache, pack_local_conversation, unpack_local_conversation},
};

// ---------------------------------------------------------------------------
// Session-scoped LRU read cache
// ---------------------------------------------------------------------------

/// Maximum cached conversations. Each entry is ~10-50 KB; 20 entries bounds
/// memory at roughly 1 MB.
const CACHE_CAP: usize = 20;

type CacheKey = (Arc<str>, Arc<str>);

/// In-memory cache of recently loaded `LocalConversation` values keyed by
/// `(account_id, manifest_key)`. Avoids repeated `TableDB` I/O + Cap'n Proto
/// deserialization when the same conversation is accessed multiple times in a
/// sync cycle.
static CONVERSATION_CACHE: LazyLock<Mutex<HashMap<CacheKey, LocalConversation>>> =
    LazyLock::new(|| Mutex::new(HashMap::with_capacity(CACHE_CAP)));

/// Parallel cache of serialized sub-model bytes. Lets `pack_local_conversation`
/// skip re-serializing unchanged sub-models when only messages changed — the
/// common case on every send and watcher update.
static PACK_CACHE: LazyLock<Mutex<HashMap<CacheKey, SubModelCache>>> =
    LazyLock::new(|| Mutex::new(HashMap::with_capacity(CACHE_CAP)));

fn cache_get(account_id: &str, manifest_key: &str) -> Option<LocalConversation> {
    let guard = CONVERSATION_CACHE
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    guard
        .get(&(Arc::from(account_id), Arc::from(manifest_key)) as &CacheKey)
        .cloned()
}

fn cache_put(account_id: &str, manifest_key: &str, conv: &LocalConversation) {
    let mut guard = CONVERSATION_CACHE
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    // Simple eviction: clear the entire map when at capacity. This is acceptable
    // because the cache is a hot-path optimisation, not a correctness requirement.
    if guard.len() >= CACHE_CAP {
        guard.clear();
    }
    guard.insert((Arc::from(account_id), Arc::from(manifest_key)), conv.clone());
}

fn cache_remove(account_id: &str, manifest_key: &str) {
    let key = &(Arc::from(account_id), Arc::from(manifest_key)) as &CacheKey;
    CONVERSATION_CACHE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(key);
    PACK_CACHE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(key);
}

fn cache_remove_all_for_account(account_id: &str) {
    CONVERSATION_CACHE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .retain(|(acct, _), _| acct.as_ref() != account_id);
    PACK_CACHE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .retain(|(acct, _), _| acct.as_ref() != account_id);
}

/// Clear all cached conversations. Called on session teardown so stale entries
/// from a previous session never survive into the next login.
pub fn clear_cache() {
    CONVERSATION_CACHE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clear();
    PACK_CACHE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clear();
}

/// Takes (removes) a pack cache entry for the given key, returning a default
/// if none exists. The caller is expected to pass it to `pack_local_conversation`
/// and then store the updated cache back via `pack_cache_put`.
fn pack_cache_take(account_id: &str, manifest_key: &str) -> SubModelCache {
    PACK_CACHE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&(Arc::from(account_id), Arc::from(manifest_key)) as &CacheKey)
        .unwrap_or_default()
}

fn pack_cache_put(account_id: &str, manifest_key: &str, cache: SubModelCache) {
    let mut guard = PACK_CACHE
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if guard.len() >= CACHE_CAP {
        guard.clear();
    }
    guard.insert((Arc::from(account_id), Arc::from(manifest_key)), cache);
}

/// Composes a storage key scoped to the user's identity.
/// Uses `\0` separator since neither identity keys nor manifest keys contain null bytes.
fn storage_key(identity_key: &str, manifest_key: &str) -> Vec<u8> {
    let mut key = Vec::with_capacity(identity_key.len() + 1 + manifest_key.len());
    key.extend_from_slice(identity_key.as_bytes());
    key.push(0);
    key.extend_from_slice(manifest_key.as_bytes());
    key
}

async fn load_with_key(key: &[u8]) -> Result<(LocalConversation, SubModelCache)> {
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
                pack_local_conversation(
                    &decoded.conversation,
                    &mut SubModelCache::default(),
                )?,
                LOCAL_CONV_TYPE_NAME,
            );
        }
        return Ok((decoded.conversation, decoded.pack_cache));
    }
    Ok((LocalConversation::default(), SubModelCache::default()))
}

async fn save_with_key_owned(
    key: &[u8],
    conv: LocalConversation,
    pack_cache: SubModelCache,
) -> Result<SubModelCache> {
    let (snapshot, updated_cache) =
        crate::helpers::async_utils::spawn_blocking(move || {
            let mut cache = pack_cache;
            let bytes = pack_local_conversation(&conv, &mut cache)?;
            Ok::<_, anyhow::Error>((bytes, cache))
        })
        .await??;
    let table = Table::open(CONV_TABLE, DUAL_FORMAT_TABLE_COLS).await?;
    table.store(COL_SNAPSHOT, key, &snapshot).await?;
    Ok(updated_cache)
}

/// Load a conversation from local storage. Returns `Default` if not found.
/// Resolves the current user's account ID automatically.
///
/// Fast path: checks in-memory cache, then Cap'n Proto snapshot (col 0).
/// On cache miss, also seeds the pack cache from the raw sub-model bytes.
pub async fn load(manifest_key: &str) -> Result<LocalConversation> {
    let ctx = UserCtx::try_current().context("Not logged in")?;
    let account_id: &str = ctx.account_id.as_ref();
    if let Some(cached) = cache_get(account_id, manifest_key) {
        return Ok(cached);
    }
    let (conv, sub_cache) = load_with_key(&storage_key(account_id, manifest_key)).await?;
    cache_put(account_id, manifest_key, &conv);
    pack_cache_put(account_id, manifest_key, sub_cache);
    Ok(conv)
}

/// Save a conversation to local storage.
/// Resolves the current user's account ID automatically.
///
/// Writes Cap'n Proto snapshot (col 0) only for fast reads.
/// Uses the sub-model pack cache to skip re-serializing unchanged sub-models.
/// Updates both in-memory caches on success.
pub async fn save(manifest_key: &str, conv: impl Into<LocalConversation>) -> Result<()> {
    let ctx = UserCtx::try_current().context("Not logged in")?;
    let account_id: &str = ctx.account_id.as_ref();
    let owned = conv.into();
    let sub_cache = pack_cache_take(account_id, manifest_key);
    let updated = save_with_key_owned(
        &storage_key(account_id, manifest_key),
        owned.clone(),
        sub_cache,
    )
    .await?;
    cache_put(account_id, manifest_key, &owned);
    pack_cache_put(account_id, manifest_key, updated);
    Ok(())
}

/// Load for a specific account — used by sync queue where the operation's
/// user may differ from the current USER signal.
///
/// Fast path: checks in-memory cache, then Cap'n Proto snapshot (col 0).
/// On cache miss, also seeds the pack cache from the raw sub-model bytes.
pub async fn load_for_account(account_id: &str, manifest_key: &str) -> Result<LocalConversation> {
    if let Some(cached) = cache_get(account_id, manifest_key) {
        return Ok(cached);
    }
    let (conv, sub_cache) = load_with_key(&storage_key(account_id, manifest_key)).await?;
    cache_put(account_id, manifest_key, &conv);
    pack_cache_put(account_id, manifest_key, sub_cache);
    Ok(conv)
}

/// Save for a specific account — used by sync queue.
/// Writes Cap'n Proto snapshot (col 0) only. Uses the sub-model pack cache to
/// skip re-serializing unchanged sub-models. Updates both in-memory caches.
pub async fn save_for_account(
    account_id: &str,
    manifest_key: &str,
    conv: impl Into<LocalConversation>,
) -> Result<()> {
    let owned = conv.into();
    let sub_cache = pack_cache_take(account_id, manifest_key);
    let updated = save_with_key_owned(
        &storage_key(account_id, manifest_key),
        owned.clone(),
        sub_cache,
    )
    .await?;
    cache_put(account_id, manifest_key, &owned);
    pack_cache_put(account_id, manifest_key, updated);
    Ok(())
}

/// Save for a specific account by consuming the conversation value.
/// Useful in merge pipelines where the merged value is already owned.
/// Uses the sub-model pack cache. Updates both in-memory caches.
pub async fn save_for_account_owned(
    account_id: &str,
    manifest_key: &str,
    conv: LocalConversation,
) -> Result<()> {
    cache_put(account_id, manifest_key, &conv);
    let sub_cache = pack_cache_take(account_id, manifest_key);
    let updated = save_with_key_owned(
        &storage_key(account_id, manifest_key),
        conv,
        sub_cache,
    )
    .await?;
    pack_cache_put(account_id, manifest_key, updated);
    Ok(())
}

/// Delete a single conversation for a specific account.
/// Invalidates the in-memory cache entry.
pub async fn delete_for_account(account_id: &str, manifest_key: &str) -> Result<()> {
    cache_remove(account_id, manifest_key);
    let key = storage_key(account_id, manifest_key);
    let table = Table::open(CONV_TABLE, DUAL_FORMAT_TABLE_COLS).await?;
    table.delete(COL_SNAPSHOT, &key).await?;
    // Best-effort clean automerge column as well.
    crate::nonfatal!("chat.local_store", "Failed to delete automerge column for conversation", table.delete(COL_AUTOMERGE, &key).await);
    Ok(())
}

/// Delete all conversations for a given account. Scans all keys in the table
/// and removes those prefixed with `{account_id}\0`.
/// Invalidates all cached entries for this account.
pub async fn delete_all_for_account(account_id: &str) -> Result<()> {
    cache_remove_all_for_account(account_id);
    let table = Table::open(CONV_TABLE, DUAL_FORMAT_TABLE_COLS).await?;
    let raw = table.raw();
    let mut prefix = Vec::with_capacity(account_id.len() + 1);
    prefix.extend_from_slice(account_id.as_bytes());
    prefix.push(0);
    for key in raw.get_keys(0).await? {
        if key.starts_with(&prefix) {
            crate::nonfatal!("chat.local_store", "Failed to delete LocalConversation snapshot row", raw.delete(COL_SNAPSHOT, &key).await);
            crate::nonfatal!("chat.local_store", "Failed to delete LocalConversation automerge row", raw.delete(COL_AUTOMERGE, &key).await);
        }
    }
    Ok(())
}
