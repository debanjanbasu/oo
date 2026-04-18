use std::sync::Arc;

use dioxus::logger::tracing::warn;
use veilid_core::{DHTSchema, NodeId, RecordKey, ValueSubkeyRangeSet};

use crate::{
    CONVERSATION_META,
    chat::{
        conversation::ConversationMetaSnapshot, invite::handle_conversation_invite, local_store,
        manager::is_watched_conversation, manifest::MemberStatus, record,
        watcher::handle_conversation_change,
    },
    components::report_overlay_error,
    config,
    helpers::{async_utils::now_epoch_millis, spawn},
    session::epoch as session,
    storage::background_errors::report_nonfatal,
    user::ctx::UserCtx,
    veilid::core::get_veilid_api,
};

use super::wire::{PeerSignal, SenderProof};

struct AuthenticatedConversationSignal {
    conv_key_str: Arc<str>,
    sender_identity: Arc<str>,
}

fn apply_typing_from_peer(key: Arc<str>, peer: Arc<str>, now: u64) {
    CONVERSATION_META.with_mut(|map| {
        let entry = map
            .entry(key)
            .or_insert_with(ConversationMetaSnapshot::default);
        if entry.typing_at > 0 && now.saturating_sub(entry.typing_at) > config::typing::STALE_MS {
            entry.typing_peers.clear();
        }
        entry.typing_peers.insert(peer);
        entry.typers_count = u32::try_from(entry.typing_peers.len()).unwrap_or(u32::MAX);
        entry.typing_at = now;
    });
}

fn clear_typing_entry(entry: &mut ConversationMetaSnapshot, peer: &str) {
    if entry.typing_peers.is_empty() {
        return;
    }
    if !entry.typing_peers.remove(peer) {
        return;
    }
    entry.typers_count = u32::try_from(entry.typing_peers.len()).unwrap_or(u32::MAX);
    if entry.typers_count == 0 {
        entry.typing_at = 0;
    }
}

fn clear_typing_from_peer(key: &str, peer: &str) {
    CONVERSATION_META.with_mut(|map| {
        if let Some(entry) = map.get_mut(key) {
            clear_typing_entry(entry, peer);
        }
    });
}

const fn member_can_signal(status: MemberStatus) -> bool {
    matches!(status, MemberStatus::Active)
}

async fn derive_sender_identity(proof: &SenderProof) -> Option<RecordKey> {
    let Ok(schema) = DHTSchema::dflt(16) else {
        warn!("Failed to build identity schema while verifying peer signal sender");
        return None;
    };
    let Ok(api) = get_veilid_api().await else {
        warn!("Failed to access Veilid API while verifying peer signal sender");
        return None;
    };
    match api
        .get_dht_record_key(schema, proof.sender_public_key.clone(), None)
        .await
    {
        Ok(record_key) => Some(record_key),
        Err(e) => {
            warn!("Failed to derive sender identity from proof: {e}");
            None
        }
    }
}

async fn verify_conversation_signal_sender(signal: &PeerSignal) -> Option<RecordKey> {
    let conv_key = signal.conversation_key()?;
    let Some(wire_sender_identity) = signal.sender_identity() else {
        warn!(
            "Rejected legacy unsigned {} signal for conversation {}",
            signal.kind_name(),
            conv_key,
        );
        return None;
    };
    let Some(proof) = signal.sender_proof() else {
        warn!(
            "Rejected unsigned {} signal for conversation {}",
            signal.kind_name(),
            conv_key,
        );
        return None;
    };
    match proof.verify(&signal.unsigned_bytes()).await {
        Ok(true) => {}
        Ok(false) => {
            warn!(
                "Rejected {} signal with invalid sender proof for conversation {}",
                signal.kind_name(),
                conv_key,
            );
            return None;
        }
        Err(e) => {
            warn!(
                "Failed to verify {} sender proof for conversation {}: {e}",
                signal.kind_name(),
                conv_key,
            );
            return None;
        }
    }
    let Some(derived_sender_identity) = derive_sender_identity(proof).await else {
        warn!(
            "Rejected {} signal because sender identity could not be derived for conversation {}",
            signal.kind_name(),
            conv_key,
        );
        return None;
    };
    if derived_sender_identity != *wire_sender_identity {
        warn!(
            "Rejected {} signal with mismatched sender identity {} for conversation {} (proof derived {})",
            signal.kind_name(),
            wire_sender_identity,
            conv_key,
            derived_sender_identity,
        );
        return None;
    }
    Some(derived_sender_identity)
}

async fn authenticate_conversation_signal(
    conv_key: RecordKey,
    sender_identity: RecordKey,
    member_subkey: Option<u32>,
) -> Option<AuthenticatedConversationSignal> {
    let guard = session::SessionGuard::capture();
    let ctx = UserCtx::try_current()?;

    let conv_key_str: Arc<str> = conv_key.to_string().into();
    let sender_identity_str: Arc<str> = sender_identity.to_string().into();
    let conv = match local_store::load_for_account(&ctx.account_id, &conv_key_str).await {
        Ok(conv) if conv.has_conv_key() => conv,
        _ => return None,
    };
    if !guard.is_current() {
        return None;
    }

    let Some((member_index, member)) = conv
        .roster
        .members
        .iter()
        .enumerate()
        .find(|(_, member)| member.identity_key == *sender_identity_str)
    else {
        warn!(
            "Rejected signal from non-member {} for conversation {}",
            sender_identity_str, conv_key_str,
        );
        return None;
    };

    if !member_can_signal(member.status) {
        warn!(
            "Rejected signal from inactive member {} for conversation {}",
            sender_identity_str, conv_key_str,
        );
        return None;
    }

    if let Some(member_subkey) = member_subkey {
        let feed_subkey = record::member_feed_subkey(member_index);
        let page_subkey = record::member_page_subkey(member_index);
        if member_subkey != feed_subkey && member_subkey != page_subkey {
            warn!(
                "Rejected signal with mismatched member_subkey {} from {} for conversation {}",
                member_subkey, sender_identity_str, conv_key_str,
            );
            return None;
        }
    }

    Some(AuthenticatedConversationSignal {
        conv_key_str,
        sender_identity: sender_identity_str,
    })
}

fn handle_typing_signal(signal: PeerSignal) {
    let Some(conv_key) = signal.conversation_key().cloned() else {
        return;
    };
    let epoch = session::current_epoch();
    spawn(async move {
        let Some(sender_identity) = verify_conversation_signal_sender(&signal).await else {
            return;
        };
        let Some(signal) = authenticate_conversation_signal(conv_key, sender_identity, None).await
        else {
            return;
        };
        if !session::is_current(epoch) || !is_watched_conversation(&signal.conv_key_str) {
            return;
        }
        apply_typing_from_peer(
            signal.conv_key_str,
            signal.sender_identity,
            now_epoch_millis(),
        );
    });
}

fn handle_stop_typing_signal(signal: PeerSignal) {
    let Some(conv_key) = signal.conversation_key().cloned() else {
        return;
    };
    let epoch = session::current_epoch();
    spawn(async move {
        let Some(sender_identity) = verify_conversation_signal_sender(&signal).await else {
            return;
        };
        let Some(signal) = authenticate_conversation_signal(conv_key, sender_identity, None).await
        else {
            return;
        };
        if !session::is_current(epoch) {
            return;
        }
        clear_typing_from_peer(&signal.conv_key_str, &signal.sender_identity);
    });
}

fn handle_read_up_to_signal(signal: PeerSignal) {
    let (conv_key, timestamp) = match &signal {
        PeerSignal::ReadUpTo {
            conv_key,
            timestamp,
            ..
        } => (conv_key.clone(), *timestamp),
        _ => return,
    };
    let epoch = session::current_epoch();
    spawn(async move {
        let Some(sender_identity) = verify_conversation_signal_sender(&signal).await else {
            return;
        };
        let Some(signal) = authenticate_conversation_signal(conv_key, sender_identity, None).await
        else {
            return;
        };
        if !session::is_current(epoch) {
            return;
        }
        CONVERSATION_META.with_mut(|map| {
            if let Some(entry) = map.get_mut(&*signal.conv_key_str)
                && timestamp > entry.read_up_to
            {
                let now = now_epoch_millis();
                let max_allowed = now + 60_000;
                entry.read_up_to = timestamp.min(max_allowed);
                entry.read_at = now;
            }
        });
    });
}

fn handle_new_data_signal(signal: PeerSignal) {
    let (conv_key, member_subkey) = match &signal {
        PeerSignal::NewData {
            conv_key,
            member_subkey,
            ..
        } => (conv_key.clone(), *member_subkey),
        _ => return,
    };
    let epoch = session::current_epoch();
    spawn(async move {
        let Some(sender_identity) = verify_conversation_signal_sender(&signal).await else {
            return;
        };
        let Some(signal) =
            authenticate_conversation_signal(conv_key, sender_identity, Some(member_subkey)).await
        else {
            return;
        };
        if !session::is_current(epoch) {
            return;
        }
        handle_conversation_change(
            signal.conv_key_str.to_string(),
            ValueSubkeyRangeSet::single(member_subkey),
            epoch,
        )
        .await;
    });
}

/// Handles an incoming `AppMessage` by parsing it as a `PeerSignal` and
/// dispatching to the appropriate handler.
///
/// Conversation-scoped signals are accepted only when they carry a valid
/// sender proof. Private-route `app_message`s do not expose trusted sender
/// metadata when Veilid sender privacy is enabled, so route provenance is not
/// used for typing/read/new-data state changes.
pub fn handle_app_message(message: &[u8], _source_key: Option<&NodeId>) {
    let Ok(signal) = PeerSignal::from_bytes(message) else {
        return;
    };

    match signal {
        signal @ PeerSignal::Typing { .. } => handle_typing_signal(signal),
        signal @ PeerSignal::StopTyping { .. } => handle_stop_typing_signal(signal),
        signal @ PeerSignal::ReadUpTo { .. } => handle_read_up_to_signal(signal),
        signal @ PeerSignal::NewData { .. } => handle_new_data_signal(signal),
        PeerSignal::ConversationInvite {
            manifest_key,
            inviter_key,
        } => {
            let epoch = session::current_epoch();
            let manifest_key_str = manifest_key.to_string();
            spawn(async move {
                if !session::is_current(epoch) {
                    return;
                }
                if let Err(e) =
                    handle_conversation_invite(manifest_key, &manifest_key_str, inviter_key).await
                {
                    report_nonfatal("chat.signal", "Failed to handle conversation invite", e);
                    report_overlay_error(
                        "chat.signal",
                        "Failed to process an incoming conversation invite.",
                    );
                }
            });
        }
    }
}
