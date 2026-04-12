//! User-level sync orchestration.
//!
//! Bridges local user mutations to the DHT sync layer.
//! All operations save local first, then enqueue for background DHT sync.

use anyhow::Result;
use veilid_core::SharedSecret;

use super::session_crypto::get_session_dht_secret;
use crate::{models::pending_operation::OpType, sync::pending_ops, user::ctx::UserCtx};

/// Derives a DHT secret for a username from session memory or persisted hash.
///
/// Returns `None` if neither a live session nor a stored password hash is
/// available for the given username.
pub async fn dht_secret_for_username(username: &str) -> Option<SharedSecret> {
    if let Some(secret) = get_session_dht_secret(username) {
        return Some(secret);
    }
    let hash = match super::store::load_password_hash_opt(username).await {
        Ok(Some(h)) => h,
        Ok(None) => return None,
        Err(e) => {
            dioxus::logger::tracing::warn!("Failed to load password hash for {username}: {e}");
            return None;
        }
    };
    match super::record::derive_dht_secret(&hash).await {
        Ok(secret) => Some(secret),
        Err(e) => {
            dioxus::logger::tracing::warn!("Failed to derive DHT secret for {username}: {e}");
            None
        }
    }
}

/// Enqueues a `CreateIdentity` operation — no `dht_key` guard.
/// Called after onboarding when the DHT identity doesn't exist yet.
pub async fn enqueue_create_identity(user: &super::User) -> Result<()> {
    let ctx = UserCtx::from_user(user);
    let op = ctx.new_op(OpType::CreateIdentity, Vec::<u8>::new());
    pending_ops::enqueue(op).await
}
