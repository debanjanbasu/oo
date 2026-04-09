//! User-specific syncable data models for DHT replication via automerge.
//!
//! These structs derive `Reconcile` + `Hydrate` from autosurgeon, enabling
//! automatic CRDT-based merging when the same identity is modified on
//! multiple devices.

use autosurgeon::{Hydrate, Reconcile};

use crate::{
    compression::codec::CompressionDomain,
    helpers::sync::store_trait::DhtSubkey,
    user::User,
};

/// Profile data synced across devices (DHT subkey 0).
#[derive(Debug, Clone, Default, PartialEq, Eq, Reconcile, Hydrate)]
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

impl DhtSubkey for SyncProfile {
    const SUBKEY: u32 = 0;
    const DOMAIN: CompressionDomain = CompressionDomain::Structured;
}

/// Security settings synced across devices (DHT subkey 1).
#[derive(Debug, Clone, Default, PartialEq, Eq, Reconcile, Hydrate)]
pub struct SyncSecurity {
    pub pin_hash: String,
    pub biometrics_enabled: bool,
}

impl From<&User> for SyncSecurity {
    fn from(user: &User) -> Self {
        Self {
            pin_hash: user.pin_hash().to_string(),
            biometrics_enabled: user.biometrics_enabled(),
        }
    }
}

impl DhtSubkey for SyncSecurity {
    const SUBKEY: u32 = 1;
    const DOMAIN: CompressionDomain = CompressionDomain::Structured;
}
