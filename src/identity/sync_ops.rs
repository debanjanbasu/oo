//! Identity-related sync operation handlers extracted from `sync/init.rs`.

use std::str;

use anyhow::{anyhow, Result};
use veilid_core::{bytes::Bytes, BareSharedSecret, Nonce, SharedSecret, VALID_CRYPTO_KINDS};

use crate::{
    helpers::sync::background_errors::report_nonfatal,
    helpers::encryption::crypto_system,
    identity::context::IdentityContext,
    identity::{models::{SyncProfile, SyncSecurity}, record as identity_record},
    models::{
        app_state::AppState,
        pending_operation::PendingOperation,
        user::{self, get_session_crypto},
    },
    sync::pending_ops,
    veilid::core::parse_record_key,
    USER,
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
    identity_record::reencrypt_subkeys(
        &ctx.key,
        &SharedSecret::new(VALID_CRYPTO_KINDS[0], BareSharedSecret::new(&old_secret_bytes)),
        &ctx.secret,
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

pub async fn sync_profile_and_security_op(
    _op: &PendingOperation,
    ctx: &IdentityContext,
) -> Result<()> {
    sync_profile_and_security(ctx).await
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
        str::from_utf8(&op.payload)
            .ok()
            .and_then(|s| parse_record_key(s).ok())
    };

    let app_state = AppState::default();
    let mut created_new_identity = false;
    let dht_key = if let Some(key) = key_from_payload {
        key
    } else {
        created_new_identity = true;
        let key = identity_record::create_identity_record(&user, &app_state, &secret).await?;
        let mut updated_op = op.clone();
        updated_op.payload = Bytes::copy_from_slice(key.to_string().as_bytes());
        if let Err(e) = pending_ops::update_op(updated_op).await {
            report_nonfatal(
                "identity.sync_ops",
                "Failed to persist create-identity provisional key payload",
                e,
            );
        }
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

    USER.with_mut(|u| {
        if let Some(current) = u
            && current.username() == op.username.as_ref()
        {
            current.set_dht_key(&dht_key.to_string());
        }
    });

    if let Err(e) = identity_record::create_directory_entry(&op.username, &dht_key).await {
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
