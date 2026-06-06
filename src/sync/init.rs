//! Handler registration for all sync operation types.
//!
//! Called once during app startup (before [`super::queue::start_background_processor`])
//! to populate the handler registry.

use std::{collections::HashMap, str};

use anyhow::{Context, Result};

use crate::{
    chat::{
        chat_helpers,
        contact::ContactList,
        conversation::ConversationIndex,
        local_store,
        record as chat_record,
        signal::{self, PeerSignal},
    },
    models::{
        app_state::AppState,
        pending_operation::{OpType, PendingOperation},
        totp::TotpTokenList,
    },
    storage::{
        background_errors::{ErrorSeverity, report_nonfatal_with_severity},
        store_trait::DhtSubkey,
    },
    sync::{
        handler::{CtxRequirement, HandlerEntry, init_registry},
        pending_ops::is_current,
        queue_policy::RetryableOpError,
    },
    user::{
        identity_context::IdentityContext,
        record as identity_record,
        sync_models::{SyncAppState, SyncProfile, SyncSecurity},
    },
    user::{ctx::UserCtx, sync_ops},
    veilid::{core::parse_record_key, dict_sync, sync_manager},
};

/// Register all core sync handlers.
pub fn register_all_handlers() -> Result<()> {
    let mut map = HashMap::new();
    collect_identity_handlers(&mut map);
    collect_child_handlers(&mut map);
    collect_conv_handlers(&mut map);
    collect_system_handlers(&mut map);
    init_registry(map)
}

fn insert_entries<const N: usize>(
    map: &mut HashMap<OpType, HandlerEntry>,
    entries: [(OpType, HandlerEntry); N],
) {
    for (op_type, entry) in entries {
        map.insert(op_type, entry);
    }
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

macro_rules! identity_no_op_entry {
    ($op:expr, $handler:path) => {
        (
            $op,
            HandlerEntry {
                ctx: CtxRequirement::Identity,
                run: |_op, ctx| {
                    Box::pin(async move {
                        let id = ctx.identity()?;
                        $handler(id).await
                    })
                },
            },
        )
    };
}

fn collect_identity_handlers(map: &mut HashMap<OpType, HandlerEntry>) {
    insert_entries(
        map,
        [
            identity_sync_entry!(OpType::Profile, sync_subkey::<SyncProfile>),
            identity_sync_entry!(OpType::Security, sync_subkey::<SyncSecurity>),
            identity_no_op_entry!(OpType::ProfileAndSecurity, sync_ops::sync_profile_and_security),
            identity_op_entry!(OpType::Pointers, sync_ops::sync_pointers),
            conv_sync_entry!(OpType::ReencryptSubkeys, sync_ops::reencrypt_subkeys),
        ],
    );
    map.insert(
        OpType::Keypair,
        HandlerEntry {
            ctx: CtxRequirement::Identity,
            run: |_op, ctx| {
                Box::pin(async move {
                    let id = ctx.identity()?;
                    sync_manager::with_record(
                        id.key.clone(),
                        Some(id.keypair.clone()),
                        |key| async move {
                            identity_record::write_keypair_blob(&key, &id.user).await
                        },
                    )
                    .await
                })
            },
        },
    );
    map.insert(
        OpType::DictPublish,
        HandlerEntry {
            ctx: CtxRequirement::Identity,
            run: |_op, ctx| {
                Box::pin(async move {
                    let id = ctx.identity()?;
                    dict_sync::publish_to_dht(id.key.clone(), id.keypair.clone(), &id.secret).await
                })
            },
        },
    );
}

fn collect_child_handlers(map: &mut HashMap<OpType, HandlerEntry>) {
    insert_entries(
        map,
        [
            identity_sync_entry!(OpType::Totp, sync_child_crdt::<TotpTokenList>),
            identity_sync_entry!(OpType::Chat, sync_child_crdt::<ConversationIndex>),
            identity_sync_entry!(OpType::ChatContacts, sync_child_crdt::<ContactList>),
        ],
    );
}

fn collect_conv_handlers(map: &mut HashMap<OpType, HandlerEntry>) {
    insert_entries(
        map,
        [
            conv_sync_entry!(OpType::ConvFeedSync, chat_record::sync_conv_feed),
            conv_sync_entry!(OpType::ConvManifestSync, chat_record::sync_conv_manifest),
            conv_sync_entry!(OpType::ConvRosterSync, chat_record::sync_conv_roster),
            conv_sync_entry!(OpType::ConvKeyRingSync, chat_record::sync_conv_key_ring),
            // Archive sync re-runs the feed sync which handles rotation idempotently.
            conv_sync_entry!(OpType::ConvArchiveSync, chat_record::sync_conv_feed),
        ],
    );
    map.insert(
        OpType::ConvInviteSignal,
        HandlerEntry {
            ctx: CtxRequirement::Identity,
            run: |op, ctx| {
                Box::pin(async move {
                    let target = op
                        .target_key
                        .as_deref()
                        .ok_or_else(|| anyhow::anyhow!("invite op missing target_key"))?;
                    let signal = match PeerSignal::from_bytes(&op.payload) {
                        Ok(signal) => signal,
                        Err(e) => {
                            report_nonfatal_with_severity(
                                "sync.init",
                                ErrorSeverity::ActionRequired,
                                "Dropping incompatible conversation invite retry payload",
                                format!("op_id={}: {e}. Clear local app data after the greenfield hard cut.", op.id),
                            );
                            return Ok(());
                        }
                    };
                    let id = ctx.identity()?;
                    let delivered =
                        signal::send_signal_as(target, &signal, &id.key, &id.keypair).await;
                    if !is_current(op).await {
                        return Ok(());
                    }
                    Err(anyhow::Error::from(if delivered {
                        RetryableOpError::InviteAwaitingAck
                    } else {
                        RetryableOpError::InviteRouteUnavailable
                    }))
                })
            },
        },
    );
    map.insert(
        OpType::ConvRecordCreate,
        HandlerEntry {
            ctx: CtxRequirement::Identity,
            run: |op, ctx| {
                Box::pin(async move {
                    let id = ctx.identity()?;
                    let manifest_key_str = chat_record::bootstrap_conversation_dht(op, id).await?;

                    let conv = local_store::load_for_account(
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
                        chat_helpers::finalize_conversation_bootstrap(
                            &user_ctx,
                            &manifest_key_str,
                            &member.username,
                            &member.identity_key,
                        )
                        .await?;
                    }
                    Ok(())
                })
            },
        },
    );
}

fn collect_system_handlers(map: &mut HashMap<OpType, HandlerEntry>) {
    insert_entries(
        map,
        [
            identity_no_op_entry!(OpType::AppState, sync_app_state),
            no_ctx_entry!(OpType::Directory, sync_directory),
            no_ctx_entry!(OpType::CreateIdentity, sync_ops::create_identity),
        ],
    );
}

// ── System-level sync operation handlers ───────────────────────────────

pub async fn sync_app_state(ctx: &IdentityContext) -> Result<()> {
    let state = crate::storage::store_trait::load_local::<AppState>(ctx.key_bytes()).await?;
    let sync = SyncAppState {
        nav_order: state.nav_order,
        theme: state.theme,
        retention_policy: state.retention_policy,
    };
    sync.write_to(ctx.key.clone(), Some(ctx.keypair.clone()), &ctx.secret)
        .await
}

pub async fn sync_directory(op: &PendingOperation) -> Result<()> {
    let identity_key =
        parse_record_key(str::from_utf8(&op.payload).context("Invalid directory payload")?)?;
    identity_record::create_directory_entry(&op.username, &identity_key).await
}
