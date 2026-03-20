//! User-level sync orchestration.
//!
//! Bridges local user mutations to the DHT sync layer. Each write operation
//! (`queue_or_sync_profile`, `queue_or_sync_security`) first attempts a
//! direct DHT write if the network is available, falling back to the
//! offline pending-operations queue otherwise.

use anyhow::anyhow;
use std::str::FromStr;
use veilid_core::{KeyPair, RecordKey, SharedSecret};

use super::{
    session_crypto::get_session_crypto,
    store, User,
};
use crate::{
    helpers::sync_status::queue_or_sync,
    models::{
        pending_operation::{OpType, PendingOperation},
        sync::{SyncProfile, SyncSecurity},
    },
    veilid::{dht_sync, pending_ops},
};

/// Derives a DHT secret for a username from session memory or persisted hash.
///
/// Returns `None` if neither a live session nor a stored password hash is
/// available for the given username.
pub async fn dht_secret_for_username(username: &str) -> Option<SharedSecret> {
    if let Some(session) = get_session_crypto(username) {
        return Some(session.dht_secret);
    }
    let hash = store::load_password_hash_opt(username).await.ok()??;
    dht_sync::derive_dht_secret(&hash).await.ok()
}

/// Parses the user's `dht_key` string into a `RecordKey`.
pub(super) fn parse_dht_key(user: &User) -> Option<RecordKey> {
    if user.dht_key().is_empty() {
        return None;
    }
    RecordKey::from_str(user.dht_key()).ok()
}

/// If the user is offline or direct sync fails, the operation is enqueued
/// for background processing.
pub(super) async fn queue_or_sync_profile(user: &User) {
    if user.dht_key().is_empty() {
        return;
    }
    let user = user.clone();
    queue_or_sync(
        || do_sync_profile(&user),
        || enqueue_op(&user, OpType::Profile, SyncProfile::from(&user)),
    )
    .await;
}

/// If the user is offline or direct sync fails, the operation is enqueued
/// for background processing.
pub(super) async fn queue_or_sync_security(user: &User) {
    if user.dht_key().is_empty() {
        return;
    }
    let user = user.clone();
    queue_or_sync(
        || do_sync_security(&user),
        || enqueue_op(&user, OpType::Security, SyncSecurity::from(&user)),
    )
    .await;
}

async fn do_sync_profile(user: &User) -> anyhow::Result<()> {
    let (key, keypair, secret) = dht_context(user).await.ok_or_else(|| anyhow!("No DHT context"))?;
    let mut sync_user = user.clone();
    sync_user.keypair = Some(keypair);
    dht_sync::sync_profile(key, &sync_user, &secret).await
}

async fn do_sync_security(user: &User) -> anyhow::Result<()> {
    let (key, keypair, secret) = dht_context(user).await.ok_or_else(|| anyhow!("No DHT context"))?;
    let mut sync_user = user.clone();
    sync_user.keypair = Some(keypair);
    dht_sync::sync_security(key, &sync_user, &secret).await
}

/// Writes a CRDT-reconciled operation to the pending queue for offline sync.
async fn enqueue_op<T: autosurgeon::Reconcile>(user: &User, op_type: OpType, data: T) {
    if let Ok(payload) = crate::helpers::automerge::reconcile_to_automerge(None, &data) {
        let _ = pending_ops::enqueue(PendingOperation::new(user.username(), op_type, payload)).await;
    }
}

/// Returns the DHT key, writer keypair, and secret for a user.
async fn dht_context(user: &User) -> Option<(RecordKey, KeyPair, SharedSecret)> {
    let key = parse_dht_key(user)?;
    let username = user.username();
    let session = get_session_crypto(username);
    let keypair = session
        .as_ref()
        .map(|ctx| ctx.keypair.clone())
        .or_else(|| user.keypair.clone())?;
    let secret = if let Some(ctx) = session {
        ctx.dht_secret
    } else {
        dht_secret_for_username(username).await?
    };
    Some((key, keypair, secret))
}
