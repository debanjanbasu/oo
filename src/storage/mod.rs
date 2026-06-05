//! Persistence, sync infrastructure, and migration utilities.

use std::future::Future;

use anyhow::Result;

pub mod automerge;
pub mod background_errors;
pub mod backup;
pub mod hydration_status;
pub mod migration;
pub mod snapshots;
pub mod store_trait;
pub mod sync_status;
pub mod training_status;
pub mod upgrade_status;

/// Runs a local load -> merge -> save mutation under a per-key store lock.
///
/// Returns `Ok(Some(result))` when `merge` reports a change and save succeeds,
/// `Ok(None)` when `merge` reports no-op, or an error from load/save.
pub async fn merge_under_lock<T, R, LoadFn, LoadFut, MergeFn, SaveFn, SaveFut>(
    lock_key: &[u8],
    load: LoadFn,
    merge: MergeFn,
    save: SaveFn,
) -> Result<Option<R>>
where
    LoadFn: FnOnce() -> LoadFut,
    LoadFut: Future<Output = Result<T>>,
    MergeFn: FnOnce(&mut T) -> Option<R>,
    SaveFn: FnOnce(T) -> SaveFut,
    SaveFut: Future<Output = Result<()>>,
{
    let _guard = crate::helpers::store_lock::lock_store(lock_key).await;
    let mut local = load().await?;
    let Some(merged) = merge(&mut local) else {
        return Ok(None);
    };
    save(local).await?;
    Ok(Some(merged))
}
