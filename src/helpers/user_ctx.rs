//! Lightweight user context extracted from the `USER` global signal.
//!
//! `UserCtx` captures the authenticated user's identity fields in a single
//! read, avoiding repeated signal access and the manual extraction dance
//! that previously spread across 20+ files.

use std::sync::Arc;

use anyhow::Result;
use dioxus::prelude::ReadableExt;
use veilid_core::KeyPair;

use crate::{
    models::pending_operation::{OpType, PendingOperation},
    sync::pending_ops,
    USER,
};

/// Snapshot of the authenticated user's identity, extracted once from `USER`.
///
/// Cheap to clone (all fields are `Arc<str>` or small enum).
/// Use [`UserCtx::try_current()`] to extract from the `USER` signal.
#[derive(Clone, PartialEq, Eq)]
pub struct UserCtx {
    pub username: Arc<str>,
    pub account_id: Arc<str>,
    pub dht_key: Arc<str>,
    pub keypair: Option<KeyPair>,
}

impl UserCtx {
    /// Reads the `USER` signal once and returns `Some(UserCtx)` if logged in.
    #[must_use]
    pub fn try_current() -> Option<Self> {
        USER.with(|u| {
            u.as_ref().map(|u| Self {
                username: u.username_arc(),
                account_id: u.account_id_arc(),
                dht_key: u.dht_key_arc(),
                keypair: u.runtime.keypair.clone(),
            })
        })
    }

    /// Local `TableDB` key — `account_id` as bytes.
    #[must_use]
    pub fn storage_key(&self) -> &[u8] {
        self.account_id.as_bytes()
    }

    /// Creates a `PendingOperation` with `identity_key` pre-set.
    pub fn new_op(&self, op_type: OpType, payload: impl Into<veilid_core::bytes::Bytes>) -> PendingOperation {
        let seq = pending_ops::next_sequence_number();
        let mut op = PendingOperation::new(&self.username, op_type, payload, seq);
        op.identity_key = Arc::clone(&self.account_id);
        op
    }

    /// Creates and enqueues a `PendingOperation`, then notifies the sync loop.
    pub async fn enqueue(&self, op_type: OpType, payload: impl Into<veilid_core::bytes::Bytes>) -> Result<()> {
        let op = self.new_op(op_type, payload);
        pending_ops::enqueue(op).await?;
        crate::sync::queue::notify_sync();
        Ok(())
    }

    /// Whether this user has a DHT identity (completed onboarding).
    #[must_use]
    pub fn has_identity(&self) -> bool {
        !self.dht_key.is_empty()
    }
}
