//! Syncable data models for DHT replication via automerge.
//!
//! These structs derive `Reconcile` + `Hydrate` from autosurgeon, enabling
//! automatic CRDT-based merging when the same identity is modified on
//! multiple devices.
use std::{
    collections::HashMap,
    convert::Infallible,
    fmt::{self, Display, Formatter},
    str::FromStr,
    sync::Arc,
};

use anyhow::anyhow;
use autosurgeon::{Hydrate, Reconcile};
use veilid_core::RecordKey;

use crate::{
    compression::codec::CompressionDomain,
    helpers::sync::store_trait::DhtSubkey,
    models::user::User,
    veilid::core::parse_record_key,
};

/// Identifies a feature stored in a child DHT record.
///
/// String-based to support both core features and plugins.
/// Core: `"totp"`, `"contacts"`, `"conversations"`.
/// Plugins: reverse-DNS like `"com.example.todos"`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FeatureId(pub Arc<str>);

impl FeatureId {
    #[must_use]
    pub fn new(id: &str) -> Self {
        Self(Arc::from(id))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Display for FeatureId {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for FeatureId {
    type Err = Infallible;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self(Arc::from(s)))
    }
}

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

/// App UI state synced across devices (DHT subkey 2).
#[derive(Debug, Clone, Default, PartialEq, Eq, Reconcile, Hydrate)]
pub struct SyncAppState {
    pub nav_order: Vec<String>,
    pub theme: String,
    /// Snapshot retention policy for CRDT time-travel.
    pub retention_policy: crate::helpers::sync::snapshots::RetentionPolicy,
}

impl DhtSubkey for SyncAppState {
    const SUBKEY: u32 = 2;
    const DOMAIN: CompressionDomain = CompressionDomain::Structured;
}

/// Pointer to a child DHT record with its schema size for auto-migration.
#[derive(Debug, Clone, PartialEq, Eq, Reconcile, Hydrate)]
pub struct ChildPointer {
    /// DHT record key as string.
    pub key: String,
    /// Number of subkeys the record was created with (for migration detection).
    pub subkey_count: u16,
}

impl ChildPointer {
    /// Parses the stored key into a typed `RecordKey`.
    pub fn record_key(&self) -> anyhow::Result<RecordKey> {
        parse_record_key(&self.key).map_err(|e| anyhow!("invalid child pointer key: {e}"))
    }
}

/// Pointers to child DHT records (DHT subkey 4).
/// Each entry maps a feature identifier to its child record pointer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Reconcile, Hydrate)]
pub struct SyncPointers {
    #[autosurgeon(with = "autosurgeon::map_with_parseable_keys")]
    pub pointers: HashMap<FeatureId, ChildPointer>,
    /// Current dictionary version for compression compatibility.
    /// All devices must have this version to decompress messages correctly.
    pub dict_version: u64,
}

impl SyncPointers {
    /// Removes the cached pointer for a feature so it gets recreated on next resolve.
    pub fn remove_feature_record(&mut self, id: &FeatureId) {
        self.pointers.remove(id);
    }

    /// Returns a reference to the child pointer for the given feature.
    #[must_use]
    pub fn pointer_for(&self, id: &FeatureId) -> Option<&ChildPointer> {
        self.pointers.get(id)
    }

    /// Sets the child pointer for the given feature.
    pub fn set_pointer_for(&mut self, id: FeatureId, cp: ChildPointer) {
        self.pointers.insert(id, cp);
    }
}

impl DhtSubkey for SyncPointers {
    const SUBKEY: u32 = 4;
    const DOMAIN: CompressionDomain = CompressionDomain::Structured;
}
