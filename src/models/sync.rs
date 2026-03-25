//! Syncable data models for DHT replication via automerge.
//!
//! These structs derive `Reconcile` + `Hydrate` from autosurgeon, enabling
//! automatic CRDT-based merging when the same identity is modified on
//! multiple devices.

use std::collections::HashMap;

use autosurgeon::{Hydrate, Reconcile};

use crate::{
    helpers::sync::store_trait::DhtSubkey, models::user::User,
    veilid::compression::CompressionDomain,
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
    /// Dynamic feature mapping for infinite growth.
    pub features: HashMap<String, String>,
}

impl SyncPointers {
    /// Look up the DHT record key for a feature by its typed identifier.
    pub fn get_feature_record(&self, id: FeatureId) -> Option<&str> {
        let key = id.as_str();
        // Check dynamic features first
        if let Some(record_key) = self.features.get(key) {
            return Some(record_key);
        }
        // Fallback to legacy fields
        self.pointer_for(id).map(|cp| cp.key.as_str())
    }

    /// Set the DHT record key for a feature, keeping legacy fields in sync.
    pub fn set_feature_record(&mut self, id: FeatureId, record_key: &str, subkey_count: u16) {
        let key_string = record_key.to_string();
        self.features
            .insert(id.as_str().to_string(), key_string.clone());
        // Keep legacy fields in sync to avoid divergence after CRDT merge
        self.set_pointer_for(id, ChildPointer {
            key: key_string,
            subkey_count,
        });
    }

    /// Returns a reference to the child pointer for the given feature.
    #[must_use]
    pub const fn pointer_for(&self, id: FeatureId) -> Option<&ChildPointer> {
        match id {
            FeatureId::Totp => self.totp.as_ref(),
            FeatureId::Contacts => self.contacts.as_ref(),
            FeatureId::Conversations => self.conversations.as_ref(),
        }
    }

    /// Sets the child pointer for the given feature.
    pub fn set_pointer_for(&mut self, id: FeatureId, cp: ChildPointer) {
        match id {
            FeatureId::Totp => self.totp = Some(cp),
            FeatureId::Contacts => self.contacts = Some(cp),
            FeatureId::Conversations => self.conversations = Some(cp),
        }
    }
}

impl DhtSubkey for SyncPointers {
    const SUBKEY: u32 = 4;
    const DOMAIN: CompressionDomain = CompressionDomain::Structured;
}
