//! User-level sync orchestration.
//!
//! Bridges local user mutations to the DHT sync layer.
//! All operations save local first, then enqueue for background DHT sync.

use anyhow::Result;
use veilid_core::SharedSecret;

use super::{
    session_crypto::get_session_crypto,
    store, User,
};
use crate::{
    models::pending_operation::{OpType, PendingOperation},
    veilid::pending_ops,
};

/// Derives a DHT secret for a username from session memory or persisted hash.
///
/// Returns `None` if neither a live session nor a stored password hash is
/// available for the given username.
pub async fn dht_secret_for_username(username: &str) -> Option<SharedSecret> {
    if let Some(session) = get_session_crypto(username) {
        return Some(session.dht_secret.clone());
    }
    let hash = store::load_password_hash_opt(username).await.ok()??;
    crate::veilid::dht_sync::derive_dht_secret(&hash).await.ok()
}

/// Enqueues a sync operation for background DHT processing.
/// The queue processor will load the latest User from local storage and sync.
pub(super) async fn enqueue_user_sync(user: &User, op_type: OpType) -> Result<()> {
    if user.dht_key().is_empty() {
        return Ok(());
    }
    let seq = pending_ops::next_sequence_number().await?;
    let op = PendingOperation::new(user.username(), op_type, Vec::new(), seq);
    pending_ops::enqueue(op).await
}

/// Enqueues a `CreateIdentity` operation — no `dht_key` guard.
/// Called after onboarding when the DHT identity doesn't exist yet.
pub async fn enqueue_create_identity(username: &str) -> Result<()> {
    let seq = pending_ops::next_sequence_number().await?;
    let op = PendingOperation::new(username, OpType::CreateIdentity, Vec::new(), seq);
    pending_ops::enqueue(op).await
}
