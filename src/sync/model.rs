//! Unified model trait for local-first DHT-synced data.
//!
//! Core features (TOTP, Contacts, `ConversationIndex`) and third-party plugins
//! implement this same trait. The framework provides: local `TableDB` storage,
//! child DHT record allocation, automerge CRDT sync, zstd compression,
//! AEAD encryption, and queue-based background writes.

use anyhow::Result;
use autosurgeon::{Hydrate, Reconcile};

/// A model that persists locally and syncs to a child DHT record.
///
/// Implement this trait + derive `Reconcile` + `Hydrate`. The framework
/// handles storage, compression, encryption, and sync transparently.
pub trait SyncModel: Default + Reconcile + Hydrate + 'static {
    /// Unique identifier. Core: `"totp"`, `"contacts"`, `"conversations"`.
    /// Plugins: reverse-DNS `"com.example.todos"`.
    const ID: &'static str;

    /// Human-readable name for error messages and debug logging.
    const DISPLAY_NAME: &'static str;

    /// Schema version — bumped when serialization format changes.
    const SCHEMA_VERSION: u32;

    /// Expected number of subkeys in the child DHT record.
    const CHILD_SUBKEYS: u16 = 1;

    /// Subkey index within the child record (almost always 0).
    const SUBKEY: u32 = 0;

    /// Serialize to bytes.
    ///
    /// # Errors
    ///
    /// Returns an error if serialization fails.
    fn pack(&self) -> Result<Vec<u8>>;

    /// Deserialize from bytes. Returns `(data, schema_version)`.
    ///
    /// # Errors
    ///
    /// Returns an error if deserialization fails.
    fn unpack(bytes: &[u8]) -> Result<(Self, u32)>;
}
