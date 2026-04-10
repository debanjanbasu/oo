//! Handler registration for all sync operation types.
//!
//! Called once during app startup (before [`super::queue::start_background_processor`])
//! to populate the handler registry.

use anyhow::Result;

use crate::{
    chat::{contact::ContactList, conversation::ConversationIndex, record as chat_record},
    identity::models::{SyncProfile, SyncSecurity},
    models::{pending_operation::OpType, totp::TotpTokenList},
    sync::{
        handler::{CtxRequirement, HandlerEntry, register_handler},
        system_ops,
    },
    user::sync_ops,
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
    ])
}

fn register_system_handlers() -> Result<()> {
    register_entries([
        identity_op_entry!(OpType::AppState, system_ops::sync_app_state_op),
        no_ctx_entry!(OpType::Directory, system_ops::sync_directory),
        no_ctx_entry!(OpType::CreateIdentity, sync_ops::create_identity),
    ])
}
