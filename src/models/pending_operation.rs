//! Pending sync operation model for offline-first queue-based background sync.
//!
//! Operations are persisted to `TableDB` when offline and processed when network
//! becomes available.

use anyhow::{anyhow, Result};

use crate::{
    helpers::{
        async_utils::now_epoch_millis,
        capnp::{pack, unpack},
        migration::MIGRATION_REGISTRY,
    },
    models::generated::pending_operation_capnp,
};

/// Type of sync operation to execute against the DHT.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OpType {
    Profile,
    Security,
    AppState,
    Directory,
    Totp,
    Pointers,
    Chat,
    ChatContacts,
    CreateIdentity,
}

use veilid_core::bytes::Bytes;

#[derive(Debug, Clone)]
pub struct PendingOperation {
    pub id: u64,
    pub username: String,
    pub op_type: OpType,
    pub payload: Bytes,
    pub created_at: i64,
    pub sequence_number: u64,
    pub attempts: u32,
    pub last_error: String,
    pub scheduled_at: u64,
}

impl PendingOperation {
    pub fn new(
        username: &str,
        op_type: OpType,
        payload: impl Into<Bytes>,
        sequence_number: u64,
    ) -> Self {
        let millis = now_epoch_millis();
        Self {
            id: millis,
            username: username.to_string(),
            op_type,
            payload: payload.into(),
            #[allow(clippy::cast_possible_wrap)]
            created_at: millis as i64,
            sequence_number,
            attempts: 0,
            last_error: String::new(),
            scheduled_at: 0,
        }
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let payload = pack::<pending_operation_capnp::PendingOperation>(|mut root| {
            root.id().set(self.id);
            root.username().set_str(&self.username);
            root.op_type().set(self.op_type.into());
            root.payload().set_slice(&self.payload);
            root.created_at().set(self.created_at);
            root.sequence_number().set(self.sequence_number);
            root.attempts().set(self.attempts);
            root.last_error().set_str(&self.last_error);
            root.scheduled_at().set(self.scheduled_at);
        })?;
        let mut result = 1u32.to_le_bytes().to_vec();
        result.extend(payload);
        Ok(result)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let (migrated, _) = MIGRATION_REGISTRY.migrate_to_current("PendingOperation", bytes)?;
        let payload = &migrated[4..];
        unpack::<pending_operation_capnp::PendingOperation, _>(payload, |root| {
            let op_type = OpType::from(
                root.op_type()
                    .map_err(|_| anyhow!("Invalid OpType value"))?,
            );
            Ok(Self {
                id: root.id(),
                username: root.username().get().as_str()?.to_string(),
                op_type,
                payload: Bytes::copy_from_slice(root.payload().get().as_slice()),
                created_at: root.created_at(),
                sequence_number: root.sequence_number(),
                attempts: root.attempts(),
                last_error: root.last_error().get().as_str()?.to_string(),
                scheduled_at: root.scheduled_at(),
            })
        })
    }
}

impl From<OpType> for pending_operation_capnp::OpType {
    fn from(op: OpType) -> Self {
        match op {
            OpType::Profile => Self::Profile,
            OpType::Security => Self::Security,
            OpType::AppState => Self::AppState,
            OpType::Directory => Self::Directory,
            OpType::Totp => Self::Totp,
            OpType::Pointers => Self::Pointers,
            OpType::Chat => Self::Chat,
            OpType::ChatContacts => Self::ChatContacts,
            OpType::CreateIdentity => Self::CreateIdentity,
        }
    }
}

impl From<pending_operation_capnp::OpType> for OpType {
    fn from(op: pending_operation_capnp::OpType) -> Self {
        match op {
            pending_operation_capnp::OpType::Profile => Self::Profile,
            pending_operation_capnp::OpType::Security => Self::Security,
            pending_operation_capnp::OpType::AppState => Self::AppState,
            pending_operation_capnp::OpType::Directory => Self::Directory,
            pending_operation_capnp::OpType::Totp => Self::Totp,
            pending_operation_capnp::OpType::Pointers => Self::Pointers,
            pending_operation_capnp::OpType::Chat => Self::Chat,
            pending_operation_capnp::OpType::ChatContacts => Self::ChatContacts,
            pending_operation_capnp::OpType::CreateIdentity => Self::CreateIdentity,
        }
    }
}
