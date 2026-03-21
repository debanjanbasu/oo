//! Pending sync operation model for offline-first queue-based background sync.
//!
//! Operations are persisted to `TableDB` when offline and processed when network
//! becomes available.

use anyhow::{anyhow, Result};

use crate::{
    helpers::{
        async_utils::now_epoch_millis,
        capnp::{pack, unpack},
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
}

#[derive(Debug, Clone)]
pub struct PendingOperation {
    pub id: u64,
    pub username: String,
    pub op_type: OpType,
    pub payload: Vec<u8>,
    pub created_at: i64,
    pub retry_count: u8,
    pub last_error: Option<String>,
}

impl PendingOperation {
    pub fn new(username: &str, op_type: OpType, payload: Vec<u8>) -> Self {
        let millis = now_epoch_millis();
        Self {
            id: millis,
            username: username.to_string(),
            op_type,
            payload,
            #[allow(clippy::cast_possible_wrap)]
            created_at: millis as i64,
            retry_count: 0,
            last_error: None,
        }
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        pack::<pending_operation_capnp::PendingOperation>(|mut root| {
            root.id().set(self.id);
            root.username().set_str(&self.username);
            root.op_type().set(self.op_type.into());
            root.payload().set_slice(&self.payload);
            root.created_at().set(self.created_at);
            root.retry_count().set(self.retry_count);
            if let Some(ref err) = self.last_error {
                root.last_error().set_str(err);
            }
        })
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        unpack::<pending_operation_capnp::PendingOperation, _>(bytes, |root| {
            let op_type = OpType::from(
                root.op_type()
                    .map_err(|_| anyhow!("Invalid OpType value"))?,
            );
            let last_error = root
                .last_error()
                .get()
                .as_str()
                .ok()
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            Ok(Self {
                id: root.id(),
                username: root.username().get().as_str()?.to_string(),
                op_type,
                payload: root.payload().get().as_slice().to_vec(),
                created_at: root.created_at(),
                retry_count: root.retry_count(),
                last_error,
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
        }
    }
}
