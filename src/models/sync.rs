//! Syncable data models for DHT replication via automerge.
//!
//! These structs derive `Reconcile` + `Hydrate` from autosurgeon, enabling
//! automatic CRDT-based merging when the same identity is modified on
//! multiple devices.

use autosurgeon::{Hydrate, Reconcile};

use crate::models::user::User;

/// Profile data synced across devices (DHT subkey 0).
#[derive(Debug, Clone, PartialEq, Eq, Reconcile, Hydrate)]
pub struct SyncProfile {
    pub username: String,
    pub dob: i32,
    pub terms_accepted: bool,
}

impl From<&User> for SyncProfile {
    fn from(user: &User) -> Self {
        Self {
            username: user.username().to_string(),
            dob: user.dob_yyyymmdd(),
            terms_accepted: user.terms_accepted(),
        }
    }
}

/// Security settings synced across devices (DHT subkey 1).
#[derive(Debug, Clone, PartialEq, Eq, Reconcile, Hydrate)]
pub struct SyncSecurity {
    /// UTF-8 bytes of Argon2 PHC hash (never plaintext PIN).
    pub pin_hash: Vec<u8>,
    pub biometrics_enabled: bool,
}

impl From<&User> for SyncSecurity {
    fn from(user: &User) -> Self {
        Self {
            pin_hash: user.pin_hash().as_bytes().to_vec(),
            biometrics_enabled: user.biometrics_enabled(),
        }
    }
}

/// App UI state synced across devices (DHT subkey 2).
#[derive(Debug, Clone, PartialEq, Eq, Reconcile, Hydrate)]
pub struct SyncAppState {
    pub nav_order: Vec<String>,
}

/// Pointer to a child DHT record with its schema size for auto-migration.
#[derive(Debug, Clone, PartialEq, Eq, Reconcile, Hydrate)]
pub struct ChildPointer {
    /// DHT record key as string.
    pub key: String,
    /// Number of subkeys the record was created with (for migration detection).
    pub subkey_count: u16,
}

/// Pointers to child DHT records (DHT subkey 4).
/// Each optional field holds a reference to a feature-specific child record.
#[derive(Debug, Clone, Default, PartialEq, Eq, Reconcile, Hydrate)]
pub struct SyncPointers {
    pub totp: Option<ChildPointer>,
    pub contacts: Option<ChildPointer>,
    pub conversations: Option<ChildPointer>,
    /// Current dictionary version for compression compatibility.
    /// All devices must have this version to decompress messages correctly.
    pub dict_version: u64,
}
