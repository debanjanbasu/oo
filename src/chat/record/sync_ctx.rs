use std::future::Future;

use anyhow::{Context, Result, anyhow};
use veilid_core::{RecordKey, SharedSecret};

use crate::{
    helpers::encryption::unwrap_conversation_key,
    storage::background_errors::report_nonfatal,
    models::pending_operation::PendingOperation,
    user::identity_context::IdentityContext,
    veilid::core::parse_record_key,
};

use super::super::storage::LocalConversation;

/// Resolves the conversation key from local storage, with key ring recovery.
async fn conversation_secret(
    account_id: &str,
    target: &str,
    identity_key: &str,
    keypair: &veilid_core::KeyPair,
) -> Result<SharedSecret> {
    let conv = super::super::storage::load_for_account(account_id, target).await?;
    if conv.has_conv_key() {
        return Ok(conv.conv_secret());
    }
    if let Some(entry) = conv.key_ring.find_entry(identity_key)
        && let Ok(conv_key) = unwrap_conversation_key(
            &entry.wrapped_key,
            keypair,
            &conv.manifest.owner_identity_key,
        )
        .await
    {
        let mut updated = conv;
        updated.set_conv_key(&conv_key);
        if let Err(e) =
            super::super::storage::save_for_account(account_id, target, &updated).await
        {
            report_nonfatal("chat.record", "Failed to re-cache conversation key", e);
        }
        return Ok(conv_key);
    }
    anyhow::bail!(
        "Cannot resolve conversation key for {target}: no cached key and key ring unwrap failed"
    )
}

/// Resolved conversation sync context — shared preamble for all `sync_conv_*` functions.
pub(super) struct ConvSyncCtx {
    pub(super) record_key: RecordKey,
    pub(super) conv: LocalConversation,
    pub(super) secret: SharedSecret,
}

async fn conv_sync_preamble(
    op: &PendingOperation,
    label: &'static str,
    ctx: &IdentityContext,
) -> Result<ConvSyncCtx> {
    let (record_key, conv) = conv_target_and_local(op, label, ctx).await?;
    let secret = if conv.has_conv_key() {
        conv.conv_secret()
    } else {
        conversation_secret(
            ctx.user.account_id(),
            op.target_key.as_deref().context(label)?,
            ctx.user.dht_key(),
            &ctx.keypair,
        )
        .await?
    };
    Ok(ConvSyncCtx {
        record_key,
        conv,
        secret,
    })
}

pub(super) async fn conv_target_and_local(
    op: &PendingOperation,
    label: &'static str,
    ctx: &IdentityContext,
) -> Result<(RecordKey, LocalConversation)> {
    let target = op.target_key.as_deref().context(label)?;
    let record_key = parse_record_key(target).map_err(|e| anyhow!("Invalid {label}: {e}"))?;
    let conv = super::super::storage::load_for_account(ctx.user.account_id(), target).await?;
    Ok((record_key, conv))
}

pub(super) async fn with_conv_sync_ctx<F, Fut>(
    op: &PendingOperation,
    label: &'static str,
    ctx: &IdentityContext,
    run: F,
) -> Result<()>
where
    F: FnOnce(ConvSyncCtx, veilid_core::KeyPair) -> Fut,
    Fut: Future<Output = Result<()>>,
{
    let c = conv_sync_preamble(op, label, ctx).await?;
    run(c, ctx.keypair.clone()).await
}
