//! Syncable data models for DHT replication via automerge.
//!
//! These structs derive `Reconcile` + `Hydrate` from autosurgeon, enabling
//! automatic CRDT-based merging when the same identity is modified on
//! multiple devices.
use std::{
    collections::HashMap,
    error::Error,
    fmt::{self, Display, Formatter},
    str::FromStr,
};

use anyhow::anyhow;
use autosurgeon::{Hydrate, Reconcile};
use veilid_core::RecordKey;
use crate::{
    helpers::sync::store_trait::DhtSubkey, models::user::User,
    compression::codec::CompressionDomain,
};

/// Identifies a feature stored in a child DHT record.
///
/// Used as the key for `SyncPointers` feature registry lookups and as the
/// `FEATURE_ID` constant on [`DhtSyncableChild`](crate::helpers::sync::store_trait::DhtSyncableChild).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FeatureId {
    Totp,
    Contacts,
    Conversations,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeatureIdParseError;

impl Display for FeatureIdParseError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("unknown feature id")
    }
}

impl Error for FeatureIdParseError {}

impl FeatureId {
    /// String representation matching the DHT registry key format.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Totp => "totp",
            Self::Contacts => "contacts",
            Self::Conversations => "conversations",
        }
    }
}

impl Display for FeatureId {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl AsRef<str> for FeatureId {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl FromStr for FeatureId {
    type Err = FeatureIdParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "totp" => Ok(Self::Totp),
            "contacts" => Ok(Self::Contacts),
            "conversations" => Ok(Self::Conversations),
            _ => Err(FeatureIdParseError),
        }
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
        RecordKey::from_str(&self.key).map_err(|e| anyhow!("invalid child pointer key: {e}"))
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
    /// Set the DHT record key for a feature.
    pub fn set_feature_record(&mut self, id: FeatureId, record_key: &str, subkey_count: u16) {
        self.set_pointer_for(
            id,
            ChildPointer {
                key: record_key.to_string(),
                subkey_count,
            },
        );
    }

    /// Removes the cached pointer for a feature so it gets recreated on next resolve.
    pub fn remove_feature_record(&mut self, id: FeatureId) {
        self.pointers.remove(&id);
    }

    /// Returns a reference to the child pointer for the given feature.
    #[must_use]
    pub fn pointer_for(&self, id: FeatureId) -> Option<&ChildPointer> {
        self.pointers.get(&id)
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
