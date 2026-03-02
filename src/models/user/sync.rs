use super::{
    session_crypto::get_session_crypto,
    store, User,
};
use crate::{
    helpers::{
        automerge::reconcile_to_automerge,
        sync_status::queue_or_sync,
    },
    models::{
        pending_operation::{OpType, PendingOperation},
        sync::{SyncProfile, SyncSecurity},
    },
    veilid::{dht_sync, pending_ops},
};
use std::str::FromStr;
use veilid_core::{KeyPair, SharedSecret};

/// Derives a DHT secret for a username from session memory or persisted hash.
pub async fn dht_secret_for_username(username: &str) -> Option<SharedSecret> {
    if let Some(session) = get_session_crypto(username) {
        return Some(session.dht_secret);
    }
    let hash = store::load_password_hash_opt(username).await.ok()??;
    dht_sync::derive_dht_secret(&hash).await.ok()
}

/// Parses the user's `dht_key` string into a `RecordKey`.
pub(super) fn parse_dht_key(user: &User) -> Option<veilid_core::RecordKey> {
    if user.dht_key().is_empty() {
        return None;
    }
    veilid_core::RecordKey::from_str(user.dht_key()).ok()
}

pub(super) async fn queue_or_sync_profile(user: &User) {
    if user.dht_key().is_empty() {
        return;
    }
    let user = user.clone();
    queue_or_sync(
        || do_sync_profile(&user),
        || enqueue_profile_op(&user),
    )
    .await;
}

pub(super) async fn queue_or_sync_security(user: &User) {
    if user.dht_key().is_empty() {
        return;
    }
    let user = user.clone();
    queue_or_sync(
        || do_sync_security(&user),
        || enqueue_security_op(&user),
    )
    .await;
}

async fn do_sync_profile(user: &User) -> anyhow::Result<()> {
    let Some((key, keypair, secret)) = dht_context(user).await else {
        return Err(anyhow::anyhow!("No DHT context"));
    };
    let mut sync_user = user.clone();
    sync_user.keypair = Some(keypair);
    dht_sync::sync_profile(key, &sync_user, &secret).await
}

async fn do_sync_security(user: &User) -> anyhow::Result<()> {
    let Some((key, keypair, secret)) = dht_context(user).await else {
        return Err(anyhow::anyhow!("No DHT context"));
    };
    let mut sync_user = user.clone();
    sync_user.keypair = Some(keypair);
    dht_sync::sync_security(key, &sync_user, &secret).await
}

async fn enqueue_profile_op(user: &User) {
    let profile = SyncProfile {
        username: user.username().to_string(),
        dob: user.dob_yyyymmdd(),
        terms_accepted: user.terms_accepted(),
    };
    if let Ok(payload) = reconcile_to_automerge(None, &profile) {
        let op = PendingOperation::new(user.username(), OpType::Profile, payload);
        let _ = pending_ops::enqueue(op).await;
    }
}

async fn enqueue_security_op(user: &User) {
    let security = SyncSecurity {
        pin_hash: user.pin_hash().as_bytes().to_vec(),
        biometrics_enabled: user.biometrics_enabled(),
    };
    if let Ok(payload) = reconcile_to_automerge(None, &security) {
        let op = PendingOperation::new(user.username(), OpType::Security, payload);
        let _ = pending_ops::enqueue(op).await;
    }
}

/// Returns the DHT key, writer keypair, and secret for a user.
async fn dht_context(user: &User) -> Option<(veilid_core::RecordKey, KeyPair, SharedSecret)> {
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
