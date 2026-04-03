//! Pending sync operation model for offline-first queue-based background sync.
//!
//! Operations are persisted to `TableDB` when offline and processed when network
//! becomes available.

use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};

use anyhow::{anyhow, Result};

use crate::{
    helpers::{
        async_utils::now_epoch_millis,
        capnp::{capnp_enum_convert, pack, unpack},
    },
    models::generated::pending_operation_capnp,
};

/// Current schema version for the `PendingOperation` Cap'n Proto struct.
/// Stamped on serialization and validated on read.
const PENDING_OP_SCHEMA_VERSION: u32 = 1;

/// Monotonic counter to guarantee unique IDs even when multiple operations
/// are created within the same millisecond.
static ID_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Ensures newly generated operation IDs start at or above `next_id`.
pub fn seed_next_id(next_id: u64) {
    ID_COUNTER.fetch_max(next_id, Ordering::AcqRel);
}

/// Type of sync operation to execute against the DHT.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OpType {
    Profile,
    Security,
    ProfileAndSecurity,
    AppState,
    Directory,
    Totp,
    Pointers,
    Chat,
    ChatContacts,
    CreateIdentity,
    Keypair,
    ReencryptSubkeys,
    DictPublish,
    ConvFeedSync,
    ConvManifestSync,
    ConvRosterSync,
    ConvKeyRingSync,
}

use veilid_core::bytes::Bytes;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingOperation {
    pub id: u64,
    pub username: Arc<str>,
    pub op_type: OpType,
    pub payload: Bytes,
    pub created_at: i64,
    pub sequence_number: u64,
    pub attempts: u32,
    pub last_error: String,
    pub scheduled_at: u64,
    pub target_key: Option<String>,
}

impl PendingOperation {
    pub fn new(
        username: &str,
        op_type: OpType,
        payload: impl Into<Bytes>,
        sequence_number: u64,
    ) -> Self {
        let millis = now_epoch_millis();
        // Use full 64-bit atomic counter for globally unique, monotonic IDs.
        let id = ID_COUNTER.fetch_add(1, Ordering::AcqRel);
        Self {
            id,
            username: Arc::from(username),
            op_type,
            payload: payload.into(),
            #[allow(clippy::cast_possible_wrap)]
            created_at: millis as i64,
            sequence_number,
            attempts: 0,
            last_error: String::new(),
            scheduled_at: 0,
            target_key: None,
        }
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        pack::<pending_operation_capnp::PendingOperation>(|mut root| {
            root.schema_version().set(PENDING_OP_SCHEMA_VERSION);
            root.id().set(self.id);
            root.username().set_str(&self.username);
            root.op_type().set(self.op_type.into());
            root.payload().set_slice(&self.payload);
            root.created_at().set(self.created_at);
            root.sequence_number().set(self.sequence_number);
            root.attempts().set(self.attempts);
            root.last_error().set_str(&self.last_error);
            root.scheduled_at().set(self.scheduled_at);
            if let Some(ref tk) = self.target_key {
                root.target_key().set_str(tk);
            }
        })
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        unpack::<pending_operation_capnp::PendingOperation, _>(bytes, |root| {
            let version = root.schema_version();
            if version > PENDING_OP_SCHEMA_VERSION {
                return Err(anyhow!("Unsupported pending op schema version: {version}"));
            }
            let op_type = OpType::from(
                root.op_type()
                    .map_err(|_| anyhow!("Invalid OpType value"))?,
            );
            Ok(Self {
                id: root.id(),
                username: root.username().get().as_str()?.into(),
                op_type,
                payload: Bytes::copy_from_slice(root.payload().get().as_slice()),
                created_at: root.created_at(),
                sequence_number: root.sequence_number(),
                attempts: root.attempts(),
                last_error: root.last_error().get().as_str()?.to_string(),
                scheduled_at: root.scheduled_at(),
                target_key: {
                    let tk = root.target_key().get().as_str().unwrap_or_default();
                    if tk.is_empty() { None } else { Some(tk.to_string()) }
                },
            })
        })
    }
}

capnp_enum_convert!(OpType => pending_operation_capnp::OpType {
    Profile,
    Security,
    ProfileAndSecurity,
    AppState,
    Directory,
    Totp,
    Pointers,
    Chat,
    ChatContacts,
    CreateIdentity,
    Keypair,
    ReencryptSubkeys,
    DictPublish,
    ConvFeedSync,
    ConvManifestSync,
    ConvRosterSync,
    ConvKeyRingSync,
});
