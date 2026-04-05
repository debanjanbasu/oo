//! Storage operations for CRDT models — delegates to [`CrdtModel`] infrastructure.

pub use crate::helpers::sync::store_trait::{load_local, pull_and_merge};
