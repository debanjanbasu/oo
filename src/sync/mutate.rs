//! Unified mutation API for CRDT models.
//!
//! Every data mutation goes through [`mutate`]. Handles locking, loading,
//! saving (as automerge doc bytes), and sync queue enqueuing.

use anyhow::Result;

use crate::helpers::store_lock::lock_store;
use crate::storage::store_trait::{self as crdt, CrdtModel};
use crate::user::ctx::UserCtx;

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

/// Load, lock, mutate, save, and enqueue a [`CrdtModel`].
///
/// The closure receives `&mut T` and returns whether changes were made.
/// If changed, the model is reconciled into the local automerge doc and
/// a sync op is enqueued.
pub async fn mutate<T: CrdtModel, R>(
    ctx: &UserCtx,
    f: impl FnOnce(&mut T) -> Result<MutationResult<R>>,
) -> Result<R> {
    let _guard = lock_store(ctx.storage_key()).await;
    let mut model = crdt::load_local::<T>(ctx.storage_key()).await?;
    let outcome = f(&mut model)?;

    if outcome.changed {
        crdt::save_local::<T>(ctx.storage_key(), &model).await?;
        ctx.enqueue(T::OP_TYPE, Vec::<u8>::new()).await?;
    }

    Ok(outcome.value)
}
