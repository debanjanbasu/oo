//! Pending sync operation model for offline-first queue-based background sync.
//!
//! Operations are persisted to `TableDB` when offline and processed when network
//! becomes available.

use crate::{
    helpers::capnp::{pack, unpack},
    models::generated::pending_operation_capnp,
};
use anyhow::Result;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpType {
    Profile,
    Security,
    AppState,
    Directory,
    Totp,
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
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        Self {
            id: now.as_millis() as u64,
            username: username.to_string(),
            op_type,
            payload,
            created_at: now.as_millis() as i64,
            retry_count: 0,
            last_error: None,
        }
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        pack::<pending_operation_capnp::PendingOperation>(|mut root| {
            root.id().set(self.id);
            root.username().set_str(&self.username);
            root.op_type().set(match self.op_type {
                OpType::Profile => pending_operation_capnp::OpType::Profile,
                OpType::Security => pending_operation_capnp::OpType::Security,
                OpType::AppState => pending_operation_capnp::OpType::AppState,
                OpType::Directory => pending_operation_capnp::OpType::Directory,
                OpType::Totp => pending_operation_capnp::OpType::Totp,
            });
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
            let op_type_raw = root
                .op_type()
                .map_err(|_| anyhow::anyhow!("Invalid OpType value in schema"))?;
            let op_type = match op_type_raw {
                pending_operation_capnp::OpType::Profile => OpType::Profile,
                pending_operation_capnp::OpType::Security => OpType::Security,
                pending_operation_capnp::OpType::AppState => OpType::AppState,
                pending_operation_capnp::OpType::Directory => OpType::Directory,
                pending_operation_capnp::OpType::Totp => OpType::Totp,
            };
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
