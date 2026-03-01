//! Generic Automerge/autosurgeon helpers for CRDT serialization.

use anyhow::Result;
use automerge::AutoCommit;
use autosurgeon::{Hydrate, Reconcile};

/// Reconcile a value into an existing automerge document for proper CRDT merging.
pub fn reconcile_to_automerge<T: Reconcile>(existing: Option<&[u8]>, value: &T) -> Result<Vec<u8>> {
    let mut doc = match existing {
        Some(bytes) => AutoCommit::load(bytes)?,
        None => AutoCommit::new(),
    };
    autosurgeon::reconcile(&mut doc, value)?;
    Ok(doc.save())
}

/// Deserialize from automerge document bytes.
pub fn from_automerge<T: Hydrate>(bytes: &[u8]) -> Result<T> {
    let doc = AutoCommit::load(bytes)?;
    Ok(autosurgeon::hydrate(&doc)?)
}
