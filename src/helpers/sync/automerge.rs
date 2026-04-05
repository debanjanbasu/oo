//! Automerge document management — the single source of truth for CRDT data.
//!
//! All CRDT models are stored as raw automerge document bytes in `TableDB`.
//! This module provides load, save, reconcile, merge, and hydrate operations.

use anyhow::Result;
use automerge::AutoCommit;
use autosurgeon::{Hydrate, Reconcile};

/// Reconcile a Rust value into an automerge document, preserving CRDT history.
///
/// If `existing` is `Some`, loads the document and reconciles into it.
/// If `None`, creates a fresh document (only valid for first-time writes).
pub fn reconcile_to_automerge<T: Reconcile>(existing: Option<&[u8]>, value: &T) -> Result<Vec<u8>> {
    let mut doc = match existing {
        Some(bytes) => AutoCommit::load(bytes)?,
        None => AutoCommit::new(),
    };
    autosurgeon::reconcile(&mut doc, value)?;
    Ok(doc.save())
}

/// Hydrate a Rust value from automerge document bytes.
pub fn from_automerge<T: Hydrate>(bytes: &[u8]) -> Result<T> {
    Ok(autosurgeon::hydrate(&AutoCommit::load(bytes)?)?)
}

/// Merge a remote document into a local one, returning the merged bytes
/// and the hydrated value. If local is empty/missing, the remote doc is
/// used as-is.
///
/// Hydrates directly from the in-memory merged doc — avoids a redundant
/// serialize→deserialize round-trip.
pub fn merge_and_hydrate<T: Hydrate>(local: Option<&[u8]>, remote: &[u8]) -> Result<(Vec<u8>, T)> {
    let mut doc = match local {
        Some(local_bytes) if !local_bytes.is_empty() => {
            let mut local_doc = AutoCommit::load(local_bytes)?;
            let mut remote_doc = AutoCommit::load(remote)?;
            local_doc.merge(&mut remote_doc)?;
            local_doc
        }
        _ => AutoCommit::load(remote)?,
    };
    let value: T = autosurgeon::hydrate(&doc)?;
    Ok((doc.save(), value))
}

/// Reconcile a value into existing doc bytes (or create new), returning the
/// saved doc bytes.
pub fn reconcile_doc<T: Reconcile>(existing: Option<&[u8]>, value: &T) -> Result<Vec<u8>> {
    reconcile_to_automerge(existing, value)
}
