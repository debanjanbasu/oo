//! Unified mutation API for syncable models.
//!
//! Every data mutation — core or plugin — goes through [`mutate`].
//! Handles locking, loading, saving, and sync queue enqueuing transparently.

use anyhow::Result;

use crate::{
    helpers::{store_lock::lock_store, user_ctx::UserCtx},
    models::pending_operation::OpType,
};

use super::{model::SyncModel, storage};

/// Result of a mutation closure.
pub struct MutationResult<R = ()> {
    /// Value to return to the caller.
    pub value: R,
    /// Whether the model was modified (controls save + enqueue).
    pub changed: bool,
}

impl<R> MutationResult<R> {
    /// Shorthand for a successful mutation that changed the model.
    pub const fn modified(value: R) -> Self {
        Self {
            value,
            changed: true,
        }
    }

    /// Shorthand for no change.
    pub const fn unchanged(value: R) -> Self {
        Self {
            value,
            changed: false,
        }
    }
}

/// Load, lock, mutate, save, and enqueue a [`SyncModel`] — one call.
///
/// The closure receives `&mut T` and returns whether changes were made.
/// If changed, the model is saved locally and a sync op is enqueued.
///
/// **No awaits in the closure** — the store lock is held for the duration.
pub async fn mutate<T: SyncModel, R>(
    ctx: &UserCtx,
    f: impl FnOnce(&mut T) -> Result<MutationResult<R>>,
) -> Result<R> {
    let _guard = lock_store(ctx.storage_key()).await;
    let mut model = storage::load_local::<T>(ctx.storage_key()).await?;
    let outcome = f(&mut model)?;

    if outcome.changed {
        storage::save_local(&model, ctx.storage_key()).await?;
        ctx.enqueue(OpType::Model(T::ID), Vec::<u8>::new()).await?;
    }

    Ok(outcome.value)
}

/// Read-only load of a [`SyncModel`] (no lock needed).
pub async fn load<T: SyncModel>(ctx: &UserCtx) -> Result<T> {
    storage::load_local::<T>(ctx.storage_key()).await
}
