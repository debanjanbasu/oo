//! Lightweight user context extracted from the `USER` global signal.
//!
//! `UserCtx` captures the authenticated user's identity fields in a single
//! read, avoiding repeated signal access and the manual extraction dance
//! that previously spread across 20+ files.
//!
//! Construct via [`UserCtx::try_current()`] (from the Dioxus runtime) or
//! [`UserCtx::from_user()`] (from a `&User` reference outside the runtime).

use std::sync::Arc;

use anyhow::Result;
use dioxus::prelude::ReadableExt;
use veilid_core::{KeyPair, SharedSecret};

use crate::{
    USER,
    models::pending_operation::{OpType, PendingOperation},
    sync::pending_ops,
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

    /// Construct from a `User` reference — for use outside the Dioxus runtime
    /// (e.g., onboarding, password change).
    #[must_use]
    pub fn from_user(user: &super::User) -> Self {
        Self {
            username: user.username_arc(),
            account_id: user.account_id_arc(),
            dht_key: user.dht_key_arc(),
            keypair: user.runtime.keypair.clone(),
        }
    }

    /// Local `TableDB` key — `account_id` as bytes.
    #[must_use]
    pub fn storage_key(&self) -> &[u8] {
        self.account_id.as_bytes()
    }

    /// Creates a `PendingOperation` with `identity_key` pre-set.
    pub fn new_op(
        &self,
        op_type: OpType,
        payload: impl Into<veilid_core::bytes::Bytes>,
    ) -> PendingOperation {
        let seq = pending_ops::next_sequence_number();
        let mut op = PendingOperation::new(&self.username, op_type, payload, seq);
        op.identity_key = Arc::clone(&self.account_id);
        op
    }

    /// Creates and enqueues a `PendingOperation`.
    pub async fn enqueue(
        &self,
        op_type: OpType,
        payload: impl Into<veilid_core::bytes::Bytes>,
    ) -> Result<()> {
        let op = self.new_op(op_type, payload);
        pending_ops::enqueue(op).await?;
        Ok(())
    }

    /// Enqueue a sync op only if the user has a DHT identity.
    /// No-op (returns `Ok(())`) for pre-onboarding users.
    pub async fn enqueue_if_identity(
        &self,
        op_type: OpType,
        payload: impl Into<veilid_core::bytes::Bytes>,
    ) -> Result<()> {
        if self.dht_key.is_empty() {
            return Ok(());
        }
        self.enqueue(op_type, payload).await
    }

    /// Enqueue a conversation-targeted sync op (sets `target_key`).
    pub async fn enqueue_for_target(&self, op_type: OpType, target_key: &str) -> Result<()> {
        let mut op = self.new_op(op_type, veilid_core::bytes::Bytes::new());
        op.target_key = Some(Arc::from(target_key));
        pending_ops::enqueue(op).await?;
        Ok(())
    }

    /// Whether this user has a DHT identity (completed onboarding).
    #[must_use]
    pub fn has_identity(&self) -> bool {
        !self.dht_key.is_empty()
    }
}

/// Convenience: get the current user's keypair without constructing a full `UserCtx`.
#[must_use]
pub fn user_keypair() -> Option<KeyPair> {
    USER.with(|u| u.as_ref().and_then(|u| u.runtime.keypair.clone()))
}

/// Convenience: get the current user's DHT shared secret from session crypto.
#[must_use]
pub fn user_secret() -> Option<SharedSecret> {
    let username = USER.with(|u| u.as_ref().map(super::model::User::username_arc))?;
    super::get_session_crypto(&username).map(|s| s.dht_secret.clone())
}
