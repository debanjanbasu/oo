//! Pending sync operation model for offline-first queue-based background sync.
//!
//! Operations are persisted to `TableDB` when offline and processed when network
//! becomes available.

use std::{
    collections::HashSet,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

use anyhow::{Result, anyhow};
use dioxus::logger::tracing::warn;
use veilid_core::bytes::Bytes;

use crate::{
    helpers::{
        async_utils::now_epoch_millis,
        capnp::{pack, unpack},
    },
    storage::migration::migrate_and_unpack,
    models::generated::pending_operation_capnp,
};

/// Current schema version for the `PendingOperation` Cap'n Proto struct.
/// Stamped on serialization and validated on read.
pub const PENDING_OP_SCHEMA_VERSION: u32 = 1;
const PENDING_OP_TYPE_NAME: &str = "PendingOperation";

/// Monotonic counter to guarantee unique IDs even when multiple operations
/// are created within the same millisecond.
static ID_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Soft guardrail for distinct dynamic model IDs interned per process.
///
/// `OpType::Model` IDs remain dynamically interned and leaked to preserve
/// wire compatibility and stable `&'static str` semantics, but this threshold
/// provides early signal if assumptions about bounded ID cardinality drift.
const MAX_DYNAMIC_MODEL_IDS_SOFT: usize = 256;

/// Ensures guardrail warnings are emitted once per process.
static DYNAMIC_MODEL_ID_LIMIT_WARNED: AtomicBool = AtomicBool::new(false);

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
    ConvRecordCreate,
    ConvArchiveSync,
    ConvInviteSignal,
    /// Unified child-record sync for [`CrdtModel`] types.
    /// The string is `CrdtModel::ID` (e.g. `"totp"`, `"contacts"`).
    Model(&'static str),
}

impl OpType {
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Profile => "Profile",
            Self::Security => "Security",
            Self::ProfileAndSecurity => "Profile+Security",
            Self::AppState => "App State",
            Self::Directory => "Directory",
            Self::Totp => "TOTP",
            Self::Pointers => "Pointers",
            Self::Chat => "Chat",
            Self::ChatContacts => "Contacts",
            Self::CreateIdentity => "Identity",
            Self::Keypair => "Keypair",
            Self::ReencryptSubkeys => "Re-encrypt",
            Self::DictPublish => "Dictionary sync",
            Self::ConvFeedSync => "Feed sync",
            Self::ConvManifestSync => "Manifest sync",
            Self::ConvRosterSync => "Roster sync",
            Self::ConvKeyRingSync => "Key ring sync",
            Self::ConvRecordCreate => "Conv bootstrap",
            Self::ConvArchiveSync => "Archive sync",
            Self::ConvInviteSignal => "Invite signal",
            Self::Model(_) => "Model sync",
        }
    }
}

impl From<pending_operation_capnp::OpType> for OpType {
    fn from(v: pending_operation_capnp::OpType) -> Self {
        match v {
            pending_operation_capnp::OpType::Profile => Self::Profile,
            pending_operation_capnp::OpType::Security => Self::Security,
            pending_operation_capnp::OpType::ProfileAndSecurity => Self::ProfileAndSecurity,
            pending_operation_capnp::OpType::AppState => Self::AppState,
            pending_operation_capnp::OpType::Directory => Self::Directory,
            pending_operation_capnp::OpType::Totp => Self::Totp,
            pending_operation_capnp::OpType::Pointers => Self::Pointers,
            pending_operation_capnp::OpType::Chat => Self::Chat,
            pending_operation_capnp::OpType::ChatContacts => Self::ChatContacts,
            pending_operation_capnp::OpType::CreateIdentity => Self::CreateIdentity,
            pending_operation_capnp::OpType::Keypair => Self::Keypair,
            pending_operation_capnp::OpType::ReencryptSubkeys => Self::ReencryptSubkeys,
            pending_operation_capnp::OpType::DictPublish => Self::DictPublish,
            pending_operation_capnp::OpType::ConvFeedSync => Self::ConvFeedSync,
            pending_operation_capnp::OpType::ConvManifestSync => Self::ConvManifestSync,
            pending_operation_capnp::OpType::ConvRosterSync => Self::ConvRosterSync,
            pending_operation_capnp::OpType::ConvKeyRingSync => Self::ConvKeyRingSync,
            pending_operation_capnp::OpType::ConvRecordCreate => Self::ConvRecordCreate,
            pending_operation_capnp::OpType::ConvArchiveSync => Self::ConvArchiveSync,
            pending_operation_capnp::OpType::ConvInviteSignal => Self::ConvInviteSignal,
            pending_operation_capnp::OpType::Model => Self::Model(""),
        }
    }
}

impl From<OpType> for pending_operation_capnp::OpType {
    fn from(v: OpType) -> Self {
        match v {
            OpType::Profile => Self::Profile,
            OpType::Security => Self::Security,
            OpType::ProfileAndSecurity => Self::ProfileAndSecurity,
            OpType::AppState => Self::AppState,
            OpType::Directory => Self::Directory,
            OpType::Totp => Self::Totp,
            OpType::Pointers => Self::Pointers,
            OpType::Chat => Self::Chat,
            OpType::ChatContacts => Self::ChatContacts,
            OpType::CreateIdentity => Self::CreateIdentity,
            OpType::Keypair => Self::Keypair,
            OpType::ReencryptSubkeys => Self::ReencryptSubkeys,
            OpType::DictPublish => Self::DictPublish,
            OpType::ConvFeedSync => Self::ConvFeedSync,
            OpType::ConvManifestSync => Self::ConvManifestSync,
            OpType::ConvRosterSync => Self::ConvRosterSync,
            OpType::ConvKeyRingSync => Self::ConvKeyRingSync,
            OpType::ConvRecordCreate => Self::ConvRecordCreate,
            OpType::ConvArchiveSync => Self::ConvArchiveSync,
            OpType::ConvInviteSignal => Self::ConvInviteSignal,
            OpType::Model(_) => Self::Model,
        }
    }
}

/// Interned pool of model ID strings so deserialized `&'static str` values
/// are stable and de-duplicated across the process lifetime.
static INTERNED_IDS: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();

/// Resolve a model ID string to a `&'static str`, using well-known constants
/// for core IDs and leaking into a global pool for dynamic ones.
fn intern_model_id(s: &str) -> &'static str {
    match s {
        "totp" => "totp",
        "contacts" => "contacts",
        "conversations" => "conversations",
        other => {
            let set = INTERNED_IDS.get_or_init(|| Mutex::new(HashSet::new()));
            let mut guard = set
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(&existing) = guard.get(other) {
                return existing;
            }
            let distinct_dynamic_ids = guard.len();
            if distinct_dynamic_ids >= MAX_DYNAMIC_MODEL_IDS_SOFT {
                if !DYNAMIC_MODEL_ID_LIMIT_WARNED.swap(true, Ordering::AcqRel) {
                    warn!(
                        "PendingOperation OpType::Model intern pool reached soft limit ({MAX_DYNAMIC_MODEL_IDS_SOFT}); \
                         continuing to intern to preserve behavior. distinct_dynamic_ids={distinct_dynamic_ids}, new_id={other}"
                    );
                }
                debug_assert!(
                    distinct_dynamic_ids < MAX_DYNAMIC_MODEL_IDS_SOFT,
                    "PendingOperation OpType::Model intern pool exceeded soft limit: {distinct_dynamic_ids} >= {MAX_DYNAMIC_MODEL_IDS_SOFT}"
                );
            }
            let leaked: &'static str = Box::leak(other.to_string().into_boxed_str());
            guard.insert(leaked);
            leaked
        }
    }
}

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
    pub identity_key: Arc<str>,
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
            // SAFETY: Epoch millis fit in i64 until year 292277026; no wrap in practice.
            #[allow(clippy::cast_possible_wrap)]
            created_at: millis as i64,
            sequence_number,
            attempts: 0,
            last_error: String::new(),
            scheduled_at: 0,
            target_key: None,
            identity_key: Arc::from(""),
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
            root.identity_key().set_str(&self.identity_key);
            if let OpType::Model(id) = self.op_type {
                root.model_id().set_str(id);
            }
        })
    }

    fn unpack_with_version(bytes: &[u8]) -> Result<(Self, u32)> {
        unpack::<pending_operation_capnp::PendingOperation, _>(bytes, |root| {
            let version = root.schema_version();
            if version > PENDING_OP_SCHEMA_VERSION {
                return Err(anyhow!("Unsupported pending op schema version: {version}"));
            }
            let op_type = OpType::from(
                root.op_type()
                    .map_err(|_| anyhow!("Invalid OpType value"))?,
            );
            let op_type = if matches!(op_type, OpType::Model(_)) {
                let model_id = root.model_id().get().as_str()?;
                OpType::Model(intern_model_id(model_id))
            } else {
                op_type
            };
            Ok((
                Self {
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
                        let tk = root.target_key().get().as_str()?;
                        if tk.is_empty() {
                            None
                        } else {
                            Some(tk.to_string())
                        }
                    },
                    identity_key: Arc::from(root.identity_key().get().as_str()?),
                },
                version,
            ))
        })
    }

    pub fn from_bytes_with_version(bytes: &[u8]) -> Result<(Self, u32)> {
        migrate_and_unpack(
            PENDING_OP_TYPE_NAME,
            PENDING_OP_SCHEMA_VERSION,
            bytes,
            Self::unpack_with_version,
        )
    }
}
