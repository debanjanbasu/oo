//! Handler registration for all sync operation types.
//!
//! Called once during app startup (before [`super::queue::start_background_processor`])
//! to populate the handler registry.

use std::str::{self, FromStr};

use anyhow::{anyhow, Context, Result};
use dioxus::logger::tracing::warn;
use veilid_core::{bytes::Bytes, BareSharedSecret, Nonce, RecordKey, SharedSecret, VALID_CRYPTO_KINDS};

use crate::{
    chat::{contact::ContactList, conversation::ConversationIndex, record as chat_record},
    helpers::{
        encryption::crypto_system,
        sync::store_trait::DhtSubkey,
    },
    identity::{
        context::IdentityContext,
        models::{SyncAppState, SyncProfile, SyncSecurity},
        record as identity_record,
    },
    models::{
        app_state::AppState,
        pending_operation::{OpType, PendingOperation},
        totp::TotpTokenList,
        user::{self, get_session_crypto},
    },
    sync::{
        handler::{CtxRequirement, HandlerEntry, register_handler},
        pending_ops,
    },
    USER,
};

/// Register all core sync handlers.
pub fn register_all_handlers() -> Result<()> {
    register_identity_handlers()?;
    register_child_handlers()?;
    register_conv_handlers()?;
    register_system_handlers()?;
    Ok(())
}

fn register_entries<const N: usize>(entries: [(OpType, HandlerEntry); N]) -> Result<()> {
    for (op_type, entry) in entries {
        register_handler(op_type, entry)?;
    }
    Ok(())
}

fn register_identity_handlers() -> Result<()> {
    register_entries([
        (OpType::Profile, HandlerEntry {
            ctx: CtxRequirement::Identity,
            run: |_op, ctx| Box::pin(async move {
                ctx.identity()?.sync_subkey::<SyncProfile>().await
            }),
        }),
        (OpType::Security, HandlerEntry {
            ctx: CtxRequirement::Identity,
            run: |_op, ctx| Box::pin(async move {
                ctx.identity()?.sync_subkey::<SyncSecurity>().await
            }),
        }),
        (OpType::ProfileAndSecurity, HandlerEntry {
            ctx: CtxRequirement::Identity,
            run: |_op, ctx| Box::pin(async move {
                let id = ctx.identity()?;
                tokio::try_join!(
                    id.sync_subkey::<SyncProfile>(),
                    id.sync_subkey::<SyncSecurity>(),
                )?;
                Ok(())
            }),
        }),
        (OpType::Pointers, HandlerEntry {
            ctx: CtxRequirement::Identity,
            run: |op, ctx| Box::pin(async move {
                ctx.identity()?.sync_pointers(&op.payload).await
            }),
        }),
        (OpType::Keypair, HandlerEntry {
            ctx: CtxRequirement::Identity,
            run: |_op, ctx| Box::pin(async move {
                ctx.identity()?.write_keypair().await
            }),
        }),
        (OpType::DictPublish, HandlerEntry {
            ctx: CtxRequirement::Identity,
            run: |_op, ctx| Box::pin(async move {
                ctx.identity()?.publish_dicts().await
            }),
        }),
        (OpType::ReencryptSubkeys, HandlerEntry {
            ctx: CtxRequirement::Identity,
            run: |op, ctx| Box::pin(async move {
                reencrypt_subkeys(op, ctx.identity()?).await
            }),
        }),
    ])
}

fn register_child_handlers() -> Result<()> {
    register_entries([
        (OpType::Totp, HandlerEntry {
            ctx: CtxRequirement::Identity,
            run: |_op, ctx| Box::pin(async move {
                ctx.identity()?.sync_child_crdt::<TotpTokenList>().await
            }),
        }),
        (OpType::Chat, HandlerEntry {
            ctx: CtxRequirement::Identity,
            run: |_op, ctx| Box::pin(async move {
                ctx.identity()?.sync_child_crdt::<ConversationIndex>().await
            }),
        }),
        (OpType::ChatContacts, HandlerEntry {
            ctx: CtxRequirement::Identity,
            run: |_op, ctx| Box::pin(async move {
                ctx.identity()?.sync_child_crdt::<ContactList>().await
            }),
        }),
    ])
}

fn register_conv_handlers() -> Result<()> {
    register_entries([
        (OpType::ConvFeedSync, HandlerEntry {
            ctx: CtxRequirement::Identity,
            run: |op, ctx| Box::pin(async move {
                chat_record::sync_conv_feed(op, ctx.identity()?).await
            }),
        }),
        (OpType::ConvManifestSync, HandlerEntry {
            ctx: CtxRequirement::Identity,
            run: |op, ctx| Box::pin(async move {
                chat_record::sync_conv_manifest(op, ctx.identity()?).await
            }),
        }),
        (OpType::ConvRosterSync, HandlerEntry {
            ctx: CtxRequirement::Identity,
            run: |op, ctx| Box::pin(async move {
                chat_record::sync_conv_roster(op, ctx.identity()?).await
            }),
        }),
        (OpType::ConvKeyRingSync, HandlerEntry {
            ctx: CtxRequirement::Identity,
            run: |op, ctx| Box::pin(async move {
                chat_record::sync_conv_key_ring(op, ctx.identity()?).await
            }),
        }),
    ])
}

fn register_system_handlers() -> Result<()> {
    register_entries([
        (OpType::AppState, HandlerEntry {
            ctx: CtxRequirement::Identity,
            run: |_op, ctx| Box::pin(async move {
                let id = ctx.identity()?;
                let state = crate::helpers::sync::store_trait::load_local::<AppState>(
                    id.key_bytes(),
                ).await?;
                let sync = SyncAppState {
                    nav_order: state.nav_order,
                    theme: state.theme,
                    ..SyncAppState::default()
                };
                sync.write_to(id.key.clone(), Some(id.keypair.clone()), &id.secret).await
            }),
        }),
        (OpType::Directory, HandlerEntry {
            ctx: CtxRequirement::None,
            run: |op, _ctx| Box::pin(async move {
                sync_directory(op).await
            }),
        }),
        (OpType::CreateIdentity, HandlerEntry {
            ctx: CtxRequirement::None,
            run: |op, _ctx| Box::pin(async move {
                create_identity(op).await
            }),
        }),
    ])
}

// ── Free functions extracted from `SyncQueue` ─────────────────────────

async fn sync_directory(op: &PendingOperation) -> Result<()> {
    let identity_key = RecordKey::from_str(
        str::from_utf8(&op.payload).context("Invalid directory payload")?,
    )
    .map_err(|e| anyhow!("Invalid identity key: {e}"))?;
    identity_record::create_directory_entry(&op.username, &identity_key).await
}

async fn reencrypt_subkeys(op: &PendingOperation, ctx: &IdentityContext) -> Result<()> {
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

async fn create_identity(op: &PendingOperation) -> Result<()> {
    let user = user::load_user(&op.username).await?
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
            .and_then(|s| RecordKey::from_str(s).ok())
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
            warn!("Failed to persist create-identity provisional key payload: {e}");
        }
        key
    };

    user.set_dht_key(&dht_key.to_string());

    if let Err(e) = user::store::store_user_bytes(&op.username, &user.to_packed_capnp()?).await {
        warn!(
            "DHT identity {} created but local persist failed — \
             DHT record is orphaned and will not be retried: {e}",
            dht_key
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
        warn!(
            "Directory entry creation failed for existing identity key {}: {e}",
            dht_key
        );
    }

    Ok(())
}
