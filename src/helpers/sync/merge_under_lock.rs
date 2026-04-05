use std::future::Future;

use anyhow::Result;

use crate::helpers::store_lock::lock_store;

/// Runs a local load -> merge -> save mutation under a per-key store lock.
///
/// Returns `Ok(Some(value))` when `merge` reports a change and save succeeds,
/// `Ok(None)` when `merge` reports no-op, or an error from load/save.
pub async fn merge_under_lock<T, LoadFn, LoadFut, MergeFn, SaveFn, SaveFut>(
    lock_key: &[u8],
    load: LoadFn,
    merge: MergeFn,
    save: SaveFn,
) -> Result<Option<T>>
where
    T: Clone,
    LoadFn: FnOnce() -> LoadFut,
    LoadFut: Future<Output = Result<T>>,
    MergeFn: FnOnce(&mut T) -> bool,
    SaveFn: FnOnce(T) -> SaveFut,
    SaveFut: Future<Output = Result<()>>,
{
    let _guard = lock_store(lock_key).await;
    let mut local = load().await?;
    if !merge(&mut local) {
        return Ok(None);
    }
    let merged = local.clone();
    save(local).await?;
    Ok(Some(merged))
}
