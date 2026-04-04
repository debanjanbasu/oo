//! User-level sync orchestration.
//!
//! Bridges local user mutations to the DHT sync layer.
//! All operations save local first, then enqueue for background DHT sync.

use std::sync::Arc;

use anyhow::Result;
use veilid_core::SharedSecret;

use super::{session_crypto::get_session_dht_secret, store};
use crate::{
    models::pending_operation::{OpType, PendingOperation},
    sync::pending_ops,
};

/// Derives a DHT secret for a username from session memory or persisted hash.
///
/// Returns `None` if neither a live session nor a stored password hash is
/// available for the given username.
pub async fn dht_secret_for_username(username: &str) -> Option<SharedSecret> {
    if let Some(secret) = get_session_dht_secret(username) {
        return Some(secret);
    }
    let hash = store::load_password_hash_opt(username).await.ok()??;
    crate::identity::record::derive_dht_secret(&hash).await.ok()
}

/// Enqueues a sync operation for background DHT processing.
///
/// The queue processor will load the latest User from local storage and sync.
/// Skips enqueue if the user has no DHT key (pre-onboarding).
pub async fn enqueue_user_sync(
    username: &str,
    dht_key: &str,
    account_id: &str,
    op_type: OpType,
    payload: Vec<u8>,
) -> Result<()> {
    if dht_key.is_empty() {
        return Ok(());
    }
    let seq = pending_ops::next_sequence_number();
    let mut op = PendingOperation::new(username, op_type, payload, seq);
    op.identity_key = Arc::from(account_id);
    pending_ops::enqueue(op).await
}

/// Enqueues a `CreateIdentity` operation — no `dht_key` guard.
/// Called after onboarding when the DHT identity doesn't exist yet.
pub async fn enqueue_create_identity(username: &str, account_id: &str) -> Result<()> {
    let seq = pending_ops::next_sequence_number();
    let mut op = PendingOperation::new(username, OpType::CreateIdentity, Vec::new(), seq);
    op.identity_key = Arc::from(account_id);
    pending_ops::enqueue(op).await
}
