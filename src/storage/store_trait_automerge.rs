use anyhow::{Error, Result};

use crate::{
    helpers::{async_utils::spawn_blocking, encryption::crypto_system_sync},
    storage::{
        background_errors::spawn_report,
        migration,
        snapshots::{self, DEFAULT_COMPACTION_THRESHOLD, RetentionPolicy},
    },
    user::ctx::UserCtx,
    veilid::table_store,
};

use super::{COL_AUTOMERGE, COL_SNAPSHOT, CrdtModel, DUAL_FORMAT_TABLE_COLS};

const CURRENTNESS_META_PREFIX: &[u8] = b"\0oo.currentness\0";
const AUTOMERGE_CURRENT_KIND: u8 = b'a';

/// Loads the user's saved retention policy from `AppState`.
/// Falls back to default if no user is logged in or load fails.
pub(super) async fn load_user_retention_policy() -> RetentionPolicy {
    let Some(ctx) = UserCtx::try_current() else {
        return RetentionPolicy::default();
    };
    super::load_local::<crate::models::app_state::AppState>(ctx.storage_key())
        .await
        .map_or_else(|_| RetentionPolicy::default(), |s| s.retention_policy)
}

fn currentness_meta_key(kind: u8, key: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(CURRENTNESS_META_PREFIX.len() + 1 + key.len());
    out.extend_from_slice(CURRENTNESS_META_PREFIX);
    out.push(kind);
    out.extend_from_slice(key);
    out
}

pub(super) fn snapshot_currentness_marker(snapshot: &[u8]) -> Result<Vec<u8>> {
    Ok(Vec::from(crypto_system_sync()?.generate_hash(snapshot)))
}

pub async fn load_automerge_current_marker(table: &'static str, key: &[u8]) -> Result<Option<Vec<u8>>> {
    let meta_key = currentness_meta_key(AUTOMERGE_CURRENT_KIND, key);
    table_store::load_opt(table, DUAL_FORMAT_TABLE_COLS, COL_AUTOMERGE, &meta_key)
        .await
        .map(|opt| opt.map(Into::into))
}

async fn store_automerge_current_marker(table: &'static str, key: &[u8], marker: &[u8]) -> Result<()> {
    let meta_key = currentness_meta_key(AUTOMERGE_CURRENT_KIND, key);
    table_store::store(
        table,
        DUAL_FORMAT_TABLE_COLS,
        COL_AUTOMERGE,
        &meta_key,
        marker,
    )
    .await
}

pub(super) async fn store_snapshot_and_automerge_current(
    table: &'static str,
    key: &[u8],
    snapshot: &[u8],
    automerge: &[u8],
    marker: &[u8],
) -> Result<()> {
    table_store::store(table, DUAL_FORMAT_TABLE_COLS, COL_SNAPSHOT, key, snapshot).await?;
    table_store::store(table, DUAL_FORMAT_TABLE_COLS, COL_AUTOMERGE, key, automerge).await?;
    store_automerge_current_marker(table, key, marker).await
}

fn queue_stale_snapshot_rewrite<T: CrdtModel>(table: &'static str, key: &[u8], value: &T) -> Result<()> {
    let cleaned = value.pack()?;
    migration::enqueue_stale_rewrite(
        table,
        DUAL_FORMAT_TABLE_COLS,
        COL_SNAPSHOT,
        key.to_vec(),
        cleaned,
        T::DISPLAY_NAME,
    );
    Ok(())
}

pub(super) fn load_snapshot_with_migration<T: CrdtModel>(
    table: &'static str,
    key: &[u8],
    snapshot_bytes: &[u8],
) -> Result<(T, u32)> {
    let (value, version) = migration::migrate_and_unpack(
        T::DISPLAY_NAME,
        T::SCHEMA_VERSION,
        snapshot_bytes,
        T::unpack,
    )?;
    if version < T::SCHEMA_VERSION {
        queue_stale_snapshot_rewrite::<T>(table, key, &value)?;
    }
    Ok((value, version))
}

/// Ensures the automerge doc (col 1) reflects the current snapshot (col 0).
///
/// Loads the snapshot, reconciles it into the existing automerge doc (or creates
/// a fresh doc if none exists), saves the updated doc, and returns its bytes.
/// Returns `None` if no snapshot exists.
pub(super) async fn ensure_automerge_current<T: CrdtModel>(
    name: &'static str,
    key: &[u8],
) -> Result<Option<Vec<u8>>> {
    let snapshot_bytes =
        table_store::load_opt(name, DUAL_FORMAT_TABLE_COLS, COL_SNAPSHOT, key).await?;
    let Some(snapshot_bytes) = snapshot_bytes else {
        return Ok(None);
    };

    let snapshot_marker = snapshot_currentness_marker(&snapshot_bytes)?;
    let mut existing_doc =
        table_store::load_opt(name, DUAL_FORMAT_TABLE_COLS, COL_AUTOMERGE, key).await?;

    if load_automerge_current_marker(name, key).await?.as_deref()
        == Some(snapshot_marker.as_slice())
        && let Some(doc) = existing_doc.take()
    {
        return Ok(Some(doc.into()));
    }

    let (current_value, _version) = load_snapshot_with_migration::<T>(name, key, &snapshot_bytes)?;
    let (doc_bytes, current_value) = spawn_blocking(move || {
        let doc_bytes = crate::storage::automerge::reconcile_to_automerge(
            existing_doc.as_deref(),
            &current_value,
        )?;
        Ok::<_, Error>((doc_bytes, current_value))
    })
    .await??;

    table_store::store(name, DUAL_FORMAT_TABLE_COLS, COL_AUTOMERGE, key, &doc_bytes).await?;
    store_automerge_current_marker(name, key, &snapshot_marker).await?;

    if doc_bytes.len() > DEFAULT_COMPACTION_THRESHOLD {
        let key = key.to_vec();
        let snapshot = snapshot_bytes;
        let doc = doc_bytes.clone();
        spawn_report(
            "sync.store_trait",
            "Failed to compact CRDT snapshot/doc pair",
            async move {
                let fresh_doc = spawn_blocking(move || {
                    crate::storage::automerge::reconcile_to_automerge(None, &current_value)
                        .map_err(Error::from)
                })
                .await??;
                let policy = load_user_retention_policy().await;
                snapshots::maybe_compact::<T>(
                    &key,
                    &doc,
                    &snapshot,
                    &fresh_doc,
                    &snapshot_marker,
                    DEFAULT_COMPACTION_THRESHOLD,
                    policy,
                )
                .await
                .map(|_| ())
            },
        );
    }

    Ok(Some(doc_bytes))
}
