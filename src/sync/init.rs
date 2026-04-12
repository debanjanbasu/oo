//! Handler registration for all sync operation types.
//!
//! Called once during app startup (before [`super::queue::start_background_processor`])
//! to populate the handler registry.

use anyhow::Result;

use crate::{
    chat::{
        chat_helpers, contact::ContactList, conversation::ConversationIndex,
        record as chat_record,
    },
    user::sync_models::{SyncProfile, SyncSecurity},
    models::{pending_operation::OpType, totp::TotpTokenList},
    sync::{
        handler::{CtxRequirement, HandlerEntry, register_handler},
        system_ops,
    },
    user::{ctx::UserCtx, sync_ops},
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

macro_rules! identity_sync_entry {
    ($op:expr, $method:ident) => {
        (
            $op,
            HandlerEntry {
                ctx: CtxRequirement::Identity,
                run: |_op, ctx| {
                    Box::pin(async move {
                        let id = ctx.identity()?;
                        id.$method().await
                    })
                },
            },
        )
    };
    ($op:expr, $method:ident::<$ty:ty>) => {
        (
            $op,
            HandlerEntry {
                ctx: CtxRequirement::Identity,
                run: |_op, ctx| {
                    Box::pin(async move {
                        let id = ctx.identity()?;
                        id.$method::<$ty>().await
                    })
                },
            },
        )
    };
}

macro_rules! conv_sync_entry {
    ($op:expr, $sync:expr) => {
        (
            $op,
            HandlerEntry {
                ctx: CtxRequirement::Identity,
                run: |op, ctx| {
                    Box::pin(async move {
                        let id = ctx.identity()?;
                        $sync(op, id).await
                    })
                },
            },
        )
    };
}

macro_rules! identity_op_entry {
    ($op:expr, $handler:path) => {
        (
            $op,
            HandlerEntry {
                ctx: CtxRequirement::Identity,
                run: |op, ctx| {
                    Box::pin(async move {
                        let id = ctx.identity()?;
                        $handler(op, id).await
                    })
                },
            },
        )
    };
}

macro_rules! no_ctx_entry {
    ($op:expr, $body:expr) => {
        (
            $op,
            HandlerEntry {
                ctx: CtxRequirement::None,
                run: |op, _ctx| Box::pin(async move { $body(op).await }),
            },
        )
    };
}

fn register_identity_handlers() -> Result<()> {
    register_entries([
        identity_sync_entry!(OpType::Profile, sync_subkey::<SyncProfile>),
        identity_sync_entry!(OpType::Security, sync_subkey::<SyncSecurity>),
        identity_op_entry!(
            OpType::ProfileAndSecurity,
            sync_ops::sync_profile_and_security_op
        ),
        identity_op_entry!(OpType::Pointers, sync_ops::sync_pointers),
        identity_sync_entry!(OpType::Keypair, write_keypair),
        identity_sync_entry!(OpType::DictPublish, publish_dicts),
        conv_sync_entry!(OpType::ReencryptSubkeys, sync_ops::reencrypt_subkeys),
    ])
}

fn register_child_handlers() -> Result<()> {
    register_entries([
        identity_sync_entry!(OpType::Totp, sync_child_crdt::<TotpTokenList>),
        identity_sync_entry!(OpType::Chat, sync_child_crdt::<ConversationIndex>),
        identity_sync_entry!(OpType::ChatContacts, sync_child_crdt::<ContactList>),
    ])
}

fn register_conv_handlers() -> Result<()> {
    register_entries([
        conv_sync_entry!(OpType::ConvFeedSync, chat_record::sync_conv_feed),
        conv_sync_entry!(OpType::ConvManifestSync, chat_record::sync_conv_manifest),
        conv_sync_entry!(OpType::ConvRosterSync, chat_record::sync_conv_roster),
        conv_sync_entry!(OpType::ConvKeyRingSync, chat_record::sync_conv_key_ring),
        // Archive sync re-runs the feed sync which handles rotation idempotently.
        conv_sync_entry!(OpType::ConvArchiveSync, chat_record::sync_conv_feed),
    ])?;
    register_handler(
        OpType::ConvInviteSignal,
        HandlerEntry {
            ctx: CtxRequirement::None,
            run: |op, _ctx| {
                Box::pin(async move {
                    let target = op
                        .target_key
                        .as_deref()
                        .ok_or_else(|| anyhow::anyhow!("invite op missing target_key"))?;
                    let signal =
                        crate::chat::signal::PeerSignal::from_bytes(&op.payload)?;
                    if crate::chat::signal::send_signal(target, &signal).await {
                        Ok(())
                    } else {
                        Err(anyhow::anyhow!("peer offline or no route"))
                    }
                })
            },
        },
    )?;
    register_handler(
        OpType::ConvRecordCreate,
        HandlerEntry {
            ctx: CtxRequirement::Identity,
            run: |op, ctx| {
                Box::pin(async move {
                    let id = ctx.identity()?;
                    let manifest_key_str =
                        chat_record::bootstrap_conversation_dht(op, id).await?;

                    let conv = crate::chat::local_store::load_for_account(
                        id.user.account_id(),
                        &manifest_key_str,
                    )
                    .await?;

                    let my_dht_key = id.user.dht_key();
                    let other = conv
                        .roster
                        .members
                        .iter()
                        .find(|m| m.identity_key != my_dht_key);
                    if let Some(member) = other {
                        let user_ctx = UserCtx::from_user(&id.user);
                        if let Err(e) = chat_helpers::finalize_conversation_bootstrap(
                            &user_ctx,
                            &manifest_key_str,
                            &member.username,
                            &member.identity_key,
                        )
                        .await
                        {
                            crate::storage::background_errors::report_nonfatal(
                                "sync.init",
                                "Failed to finalize conversation bootstrap",
                                e,
                            );
                        }
                    }
                    Ok(())
                })
            },
        },
    )
}

fn register_system_handlers() -> Result<()> {
    register_entries([
        identity_op_entry!(OpType::AppState, system_ops::sync_app_state_op),
        no_ctx_entry!(OpType::Directory, system_ops::sync_directory),
        no_ctx_entry!(OpType::CreateIdentity, sync_ops::create_identity),
    ])
}
