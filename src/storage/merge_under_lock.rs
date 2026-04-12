use std::future::Future;

use anyhow::Result;

use crate::helpers::store_lock::lock_store;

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
    let _guard = lock_store(lock_key).await;
    let mut local = load().await?;
    let Some(merged) = merge(&mut local) else {
        return Ok(None);
    };
    save(local).await?;
    Ok(Some(merged))
}
