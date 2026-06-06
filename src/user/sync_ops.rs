//! Identity-related sync operation handlers extracted from `sync/init.rs`.

use std::str;

use anyhow::{Result, anyhow};
use dioxus::logger::tracing::warn;
use veilid_core::{BareSharedSecret, Nonce, SharedSecret, VALID_CRYPTO_KINDS, bytes::Bytes};

use crate::{
    helpers::encryption::crypto_system,
    models::{app_state::AppState, pending_operation::{OpType, PendingOperation}},
    storage::background_errors::report_nonfatal,
    sync::pending_ops,
    user::identity_context::IdentityContext,
    user::sync_models::{SyncProfile, SyncSecurity},
    user::{self, get_session_crypto},
    veilid::core::parse_record_key,
};

pub async fn reencrypt_subkeys(op: &PendingOperation, ctx: &IdentityContext) -> Result<()> {
    crypto_system!(crypto);
    let nonce_len = crypto.nonce_length();
    if op.payload.len() <= nonce_len {
        return Err(anyhow!("Invalid encrypted old secret payload length"));
    }
    let nonce = Nonce::new(&op.payload[..nonce_len]);
    let old_secret_bytes = crypto
        .decrypt_aead(&op.payload[nonce_len..], &nonce, &ctx.secret, None)
        .map_err(|e| anyhow!("Failed to decrypt old secret from payload: {e}"))?;
    if old_secret_bytes.len() != 32 {
        return Err(anyhow!("Decrypted old secret has invalid length"));
    }
    super::record::reencrypt_subkeys(
        &ctx.key,
        &SharedSecret::new(
            VALID_CRYPTO_KINDS[0],
            BareSharedSecret::new(&old_secret_bytes),
        ),
        &ctx.secret,
        &ctx.keypair,
        &ctx.user,
    )
    .await
}

pub async fn sync_profile_and_security(ctx: &IdentityContext) -> Result<()> {
    tokio::try_join!(
        ctx.sync_subkey::<SyncProfile>(),
        ctx.sync_subkey::<SyncSecurity>(),
    )?;
    Ok(())
}

pub async fn sync_pointers(op: &PendingOperation, ctx: &IdentityContext) -> Result<()> {
    ctx.sync_pointers(&op.payload).await
}

pub async fn create_identity(op: &PendingOperation) -> Result<()> {
    let user = user::load_user(&op.username)
        .await?
        .ok_or_else(|| anyhow!("User not found"))?;

    if !user.dht_key().is_empty() {
        return Ok(());
    }

    let Some(secret) = user::dht_secret_for_username(&op.username).await else {
        return Err(anyhow!("No DHT secret available"));
    };

    let mut user = user;
    if let Some(session) = get_session_crypto(&op.username) {
        user.runtime.keypair = Some(session.keypair.clone());
    }
    if user.runtime.keypair.is_none() {
        return Err(anyhow!("No keypair available for identity creation"));
    }

    let key_from_payload = if op.payload.is_empty() {
        None
    } else {
        match str::from_utf8(&op.payload) {
            Ok(s) => parse_record_key(s).map_or_else(
                |e| {
                    warn!("CreateIdentity payload has invalid record key: {e}");
                    None
                },
                Some,
            ),
            Err(e) => {
                warn!("CreateIdentity payload is not valid UTF-8: {e}");
                None
            }
        }
    };

    let app_state = AppState::default();
    let mut created_new_identity = false;
    let dht_key = if let Some(key) = key_from_payload {
        key
    } else {
        created_new_identity = true;
        let key = super::record::create_identity_record(&user, &app_state, &secret).await?;
        let mut updated_op = op.clone();
        updated_op.payload = Bytes::copy_from_slice(key.to_string().as_bytes());
        crate::nonfatal!("identity.sync_ops", "Failed to persist create-identity provisional key payload", pending_ops::update_op(updated_op).await);
        key
    };

    user.set_dht_key(&dht_key.to_string());

    if let Err(e) = user::store::store_user_bytes(&op.username, &user.to_packed_capnp()?).await {
        report_nonfatal(
            "identity.sync_ops",
            "Identity created in DHT but local persist failed",
            format!("{dht_key}: {e}"),
        );
        return Err(e);
    }

    crate::session::phase::mutate_authenticated_user(|user| {
        if user.username() == op.username.as_ref() {
            user.set_dht_key(&dht_key.to_string());
        }
    });

    if let Err(e) = super::record::create_directory_entry(&op.username, &dht_key).await {
        if created_new_identity {
            return Err(e);
        }
        report_nonfatal(
            "identity.sync_ops",
            "Directory entry creation failed for existing identity key",
            format!("{dht_key}: {e}"),
        );
    }

    Ok(())
}

// ── Bridge helpers (formerly `user/sync_bridge.rs`) ─────────────────────

/// Derives a DHT secret for a username from session memory or persisted hash.
///
/// Returns `None` if neither a live session nor a stored password hash is
/// available for the given username.
pub async fn dht_secret_for_username(username: &str) -> Option<SharedSecret> {
    if let Some(secret) = user::session_crypto::get_session_dht_secret(username) {
        return Some(secret);
    }
    let hash = match user::store::load_password_hash_opt(username).await {
        Ok(Some(h)) => h,
        Ok(None) => return None,
        Err(e) => {
            warn!("Failed to load password hash for {username}: {e}");
            return None;
        }
    };
    match user::record::derive_dht_secret(&hash).await {
        Ok(secret) => Some(secret),
        Err(e) => {
            warn!("Failed to derive DHT secret for {username}: {e}");
            None
        }
    }
}

/// Enqueues a `CreateIdentity` operation — no `dht_key` guard.
/// Called after onboarding when the DHT identity doesn't exist yet.
pub async fn enqueue_create_identity(user: &user::User) -> Result<()> {
    let ctx = user::ctx::UserCtx::from_user(user);
    let op = ctx.new_op(OpType::CreateIdentity, Vec::<u8>::new());
    pending_ops::enqueue(op).await
}
