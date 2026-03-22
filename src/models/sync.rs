//! Syncable data models for DHT replication via automerge.
//!
//! These structs derive `Reconcile` + `Hydrate` from autosurgeon, enabling
//! automatic CRDT-based merging when the same identity is modified on
//! multiple devices.

use autosurgeon::{Hydrate, Reconcile};
use veilid_core::{RecordKey, SharedSecret, KeyPair};
use anyhow::Result;

use crate::{
    helpers::{
        sync::store_trait::DhtSubkey, automerge::{from_automerge, reconcile_to_automerge},
    },
    models::user::User,
    veilid::{compression::CompressionDomain, dht_store},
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
    pub features: std::collections::HashMap<String, String>,
}

impl SyncPointers {
    pub async fn read_from(key: RecordKey, secret: &SharedSecret) -> Result<Self> {
        let bytes = dht_store::load(key, 4, secret, CompressionDomain::Structured).await?;
        from_automerge(&bytes)
    }

    pub fn get_feature_record(&self, feature_id: &str) -> Option<String> {
        // Check dynamic features first
        if let Some(record_key) = self.features.get(feature_id) {
            return Some(record_key.clone());
        }
        // Fallback to legacy fields
        match feature_id {
            "totp" => self.totp.as_ref().map(|cp| cp.key.clone()),
            "contacts" => self.contacts.as_ref().map(|cp| cp.key.clone()),
            "conversations" => self.conversations.as_ref().map(|cp| cp.key.clone()),
            _ => None,
        }
    }
    
    pub fn set_feature_record(&mut self, feature_id: &str, record_key: &str) {
        self.features.insert(feature_id.to_string(), record_key.to_string());
    }

    pub async fn write_to(
        &self,
        key: RecordKey,
        _keypair: Option<KeyPair>,
        secret: &SharedSecret,
    ) -> Result<()> {
        let existing = dht_store::load_opt(key.clone(), 4, secret, false, CompressionDomain::Structured).await?;
        let bytes = reconcile_to_automerge(existing.as_deref(), self)?;
        dht_store::store(key, 4, &bytes, secret, CompressionDomain::Structured).await
    }
}

impl DhtSubkey for SyncPointers {
    const SUBKEY: u32 = 4;
    const DOMAIN: CompressionDomain = CompressionDomain::Structured;
}
