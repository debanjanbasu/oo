//! Syncable data models for DHT replication via automerge.
//!
//! These structs derive `Reconcile` + `Hydrate` from autosurgeon, enabling
//! automatic CRDT-based merging when the same identity is modified on
//! multiple devices.

use autosurgeon::{Hydrate, Reconcile};

/// Profile data synced across devices (DHT subkey 0).
#[derive(Debug, Clone, PartialEq, Eq, Reconcile, Hydrate)]
pub struct SyncProfile {
    pub username: String,
    pub dob: i32,
    pub terms_accepted: bool,
}

/// Security settings synced across devices (DHT subkey 1).
#[derive(Debug, Clone, PartialEq, Eq, Reconcile, Hydrate)]
pub struct SyncSecurity {
    /// UTF-8 bytes of Argon2 PHC hash (never plaintext PIN).
    pub pin_hash: Vec<u8>,
    pub biometrics_enabled: bool,
}

/// App UI state synced across devices (DHT subkey 2).
#[derive(Debug, Clone, PartialEq, Eq, Reconcile, Hydrate)]
pub struct SyncAppState {
    pub nav_order: Vec<String>,
}
