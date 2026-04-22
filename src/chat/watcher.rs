//! Chat-specific DHT change handling for SMPL conversation records.
//!
//! Handles `ValueChange` events for conversation records. Owner subkeys
//! (0–2) trigger manifest/roster/key-ring updates. Member subkeys
//! trigger feed-meta + head-page refresh, with targeted archive backfill
//! handed off to background hydration when feed metadata indicates gaps.

use std::collections::HashMap;

use veilid_core::ValueSubkeyRangeSet;

use crate::{
    chat::{
        local_store,
        manifest::{ConvSubkey, ConversationKeyRing, ConversationManifest, ConversationRoster},
    },
    session::epoch as session,
    user::ctx::UserCtx,
    veilid::core::parse_record_key,
};

#[path = "watcher_member.rs"]
mod member;
#[path = "watcher_updates.rs"]
mod updates;

use updates::{
    MemberRemoteUpdate, MemberSubkeyChange, OwnerUpdates, apply_owner_updates,
    full_conversation_subkeys, load_member_updates, load_owner_updates, member_changes_for_subkeys,
};

async fn handle_conversation_change_inner(
    ctx: UserCtx,
    manifest_key_str: &str,
    conv: local_store::LocalConversation,
    changed_subkeys: ValueSubkeyRangeSet,
    epoch: u64,
) {
    if !session::is_current(epoch) {
        return;
    }

    let guard = session::SessionGuard::capture();
    if !guard.is_current() {
        return;
    }

    let Ok(manifest_key) = parse_record_key(manifest_key_str) else {
        return;
    };
    let secret = conv.conv_secret();
    let is_full_resync = changed_subkeys.is_empty();
    let effective_subkeys = if is_full_resync {
        full_conversation_subkeys(conv.roster.members.len())
    } else {
        changed_subkeys
    };

    let manifest_changed = effective_subkeys.contains(ConversationManifest::SUBKEY);
    let roster_changed = effective_subkeys.contains(ConversationRoster::SUBKEY);
    let key_ring_changed = effective_subkeys.contains(ConversationKeyRing::SUBKEY);

    let owner_updates = if manifest_changed || roster_changed || key_ring_changed {
        load_owner_updates(
            &manifest_key,
            manifest_key_str,
            &secret,
            manifest_changed,
            roster_changed,
            key_ring_changed,
        )
        .await
    } else {
        OwnerUpdates::default()
    };
    if !guard.is_current() || !session::is_current(epoch) {
        return;
    }

    let effective_roster = owner_updates
        .roster
        .clone()
        .unwrap_or_else(|| conv.roster.clone());
    let member_changes = if is_full_resync || roster_changed {
        (0..effective_roster.members.len())
            .map(|member_index| {
                (
                    member_index,
                    MemberSubkeyChange {
                        feed_meta_changed: true,
                        page_changed: true,
                    },
                )
            })
            .collect::<HashMap<_, _>>()
    } else {
        member_changes_for_subkeys(&effective_subkeys)
    };

    let member_updates =
        load_member_updates(&manifest_key, manifest_key_str, &secret, &member_changes).await;
    if !guard.is_current() || !session::is_current(epoch) {
        return;
    }

    apply_owner_updates(&ctx.account_id, manifest_key_str, &owner_updates, epoch).await;

    for update in member_updates {
        let MemberRemoteUpdate {
            member_index,
            feed_meta,
            page_raw,
        } = update;
        member::apply_member_update(
            member::MemberUpdateTarget {
                account_id: &ctx.account_id,
                manifest_key_str,
                roster: &effective_roster,
                member_index,
                secret: Some(&secret),
                my_identity_key: Some(ctx.dht_key.as_ref()),
                epoch,
            },
            page_raw
                .as_deref()
                .and_then(|raw| member::decode_remote_page(raw, manifest_key_str, member_index)),
            feed_meta,
        )
        .await;
        if !guard.is_current() || !session::is_current(epoch) {
            return;
        }
    }
}

pub async fn handle_conversation_change_loaded(
    ctx: UserCtx,
    manifest_key_str: String,
    conv: local_store::LocalConversation,
    changed_subkeys: ValueSubkeyRangeSet,
    epoch: u64,
) {
    if !conv.has_conv_key() {
        return;
    }
    handle_conversation_change_inner(ctx, &manifest_key_str, conv, changed_subkeys, epoch).await;
}

/// Handle `ValueChange` for a conversation SMPL record.
///
/// Dispatches by subkey: owner subkeys (0–2) for manifest/roster/key-ring
/// changes, member subkeys for feed meta + head page changes.
pub async fn handle_conversation_change(
    manifest_key_str: String,
    changed_subkeys: ValueSubkeyRangeSet,
    epoch: u64,
) {
    let Some(ctx) = UserCtx::try_current() else {
        return;
    };
    if !session::is_current(epoch) {
        return;
    }

    let guard = session::SessionGuard::capture();
    let conv = match local_store::load_for_account(&ctx.account_id, &manifest_key_str).await {
        Ok(conv) if conv.has_conv_key() => conv,
        _ => return,
    };
    if !guard.is_current() || !session::is_current(epoch) {
        return;
    }

    handle_conversation_change_inner(ctx, &manifest_key_str, conv, changed_subkeys, epoch).await;
}
