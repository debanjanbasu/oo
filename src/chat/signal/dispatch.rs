use std::sync::Arc;

use dioxus::logger::tracing::warn;
use veilid_core::{DHTSchema, NodeId, RecordKey};

use crate::{
    chat::{local_store, manifest::MemberStatus, record},
    session::epoch as session,
    user::ctx::UserCtx,
    veilid::core::get_veilid_api,
};

#[path = "dispatch_handlers.rs"]
mod dispatch_handlers;

use super::wire::{PeerSignal, SenderProof};

pub(super) struct AuthenticatedConversationSignal {
    pub(super) ctx: UserCtx,
    pub(super) conv: local_store::LocalConversation,
    pub(super) conv_key_str: Arc<str>,
    pub(super) sender_identity: Arc<str>,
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

pub(super) async fn verify_claimed_signal_identity(
    signal: &PeerSignal,
    claimed_identity: &RecordKey,
    subject: &str,
) -> Option<RecordKey> {
    let Some(proof) = signal.sender_proof() else {
        warn!(
            "Rejected {} signal without sender proof for {subject}",
            signal.kind_name(),
        );
        return None;
    };
    match proof.verify(&signal.unsigned_bytes()).await {
        Ok(true) => {}
        Ok(false) => {
            warn!(
                "Rejected {} signal with invalid sender proof for {subject}",
                signal.kind_name(),
            );
            return None;
        }
        Err(e) => {
            warn!(
                "Failed to verify {} sender proof for {subject}: {e}",
                signal.kind_name(),
            );
            return None;
        }
    }
    let Some(derived_sender_identity) = derive_sender_identity(proof).await else {
        warn!(
            "Rejected {} signal because sender identity could not be derived for {subject}",
            signal.kind_name(),
        );
        return None;
    };
    if derived_sender_identity != *claimed_identity {
        warn!(
            "Rejected {} signal with mismatched sender identity {} for {subject} (proof derived {})",
            signal.kind_name(),
            claimed_identity,
            derived_sender_identity,
        );
        return None;
    }
    Some(derived_sender_identity)
}

pub(super) async fn verify_conversation_signal_sender(signal: &PeerSignal) -> Option<RecordKey> {
    let conv_key = signal.conversation_key();
    let subject = format!("conversation {conv_key}");
    verify_claimed_signal_identity(signal, signal.sender_identity(), &subject).await
}

pub(super) async fn authenticate_conversation_signal(
    conv_key: RecordKey,
    sender_identity: RecordKey,
    member_subkey: Option<u32>,
) -> Option<AuthenticatedConversationSignal> {
    let guard = session::SessionGuard::capture();
    let ctx = UserCtx::try_current()?;

    let conv_key_str: Arc<str> = Arc::from(conv_key.to_string());
    let sender_identity_str: Arc<str> = Arc::from(sender_identity.to_string());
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

    if !matches!(member.status, MemberStatus::Active) {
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
        ctx,
        conv,
        conv_key_str,
        sender_identity: sender_identity_str,
    })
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
        signal @ PeerSignal::Typing { .. } => dispatch_handlers::handle_typing_signal(signal),
        signal @ PeerSignal::StopTyping { .. } => {
            dispatch_handlers::handle_stop_typing_signal(signal);
        }
        signal @ PeerSignal::ReadUpTo { .. } => dispatch_handlers::handle_read_up_to_signal(signal),
        signal @ PeerSignal::NewData { .. } => dispatch_handlers::handle_new_data_signal(signal),
        signal @ PeerSignal::ConversationInvite { .. } => {
            dispatch_handlers::handle_conversation_invite_signal(signal);
        }
        signal @ PeerSignal::ConversationInviteAck { .. } => {
            dispatch_handlers::handle_conversation_invite_ack_signal(signal);
        }
    }
}
