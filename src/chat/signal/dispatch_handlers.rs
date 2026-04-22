use dioxus::logger::tracing::warn;
use veilid_core::ValueSubkeyRangeSet;

use crate::{
    chat::{
        conversation::{apply_typing_from_peer, clear_typing_from_peer, update_remote_read_up_to},
        invite::{handle_conversation_invite, handle_conversation_invite_ack},
        manager::is_watched_conversation,
        watcher::handle_conversation_change_loaded,
    },
    components::report_overlay_error,
    helpers::{async_utils::now_epoch_millis, spawn},
    session::epoch as session,
    storage::background_errors::report_nonfatal,
    user::ctx::UserCtx,
    veilid::core::parse_record_key,
};

use super::{
    AuthenticatedConversationSignal, authenticate_conversation_signal,
    verify_claimed_signal_identity, verify_conversation_signal_sender,
};
use crate::chat::signal::wire::PeerSignal;

pub(super) fn handle_typing_signal(signal: PeerSignal) {
    let conv_key = signal.conversation_key().clone();
    let conv_key_str = conv_key.to_string();
    if !is_watched_conversation(&conv_key_str) {
        return;
    }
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

pub(super) fn handle_stop_typing_signal(signal: PeerSignal) {
    let conv_key = signal.conversation_key().clone();
    let conv_key_str = conv_key.to_string();
    if !is_watched_conversation(&conv_key_str) {
        return;
    }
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
        clear_typing_from_peer(&signal.conv_key_str, &signal.sender_identity);
    });
}

pub(super) fn handle_read_up_to_signal(signal: PeerSignal) {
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
        update_remote_read_up_to(&signal.conv_key_str, timestamp);
    });
}

pub(super) fn handle_new_data_signal(signal: PeerSignal) {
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
        let AuthenticatedConversationSignal {
            ctx,
            conv,
            conv_key_str,
            ..
        } = signal;
        handle_conversation_change_loaded(
            ctx,
            conv_key_str.to_string(),
            conv,
            ValueSubkeyRangeSet::single(member_subkey),
            epoch,
        )
        .await;
    });
}

pub(super) fn handle_conversation_invite_signal(signal: PeerSignal) {
    let (manifest_key, inviter_key) = match &signal {
        PeerSignal::ConversationInvite {
            manifest_key,
            inviter_key,
            ..
        } => (manifest_key.clone(), inviter_key.clone()),
        _ => return,
    };
    let epoch = session::current_epoch();
    let manifest_key_str = manifest_key.to_string();
    spawn(async move {
        if !session::is_current(epoch) {
            return;
        }
        let subject = format!("conversation invite {manifest_key_str}");
        if verify_claimed_signal_identity(&signal, &inviter_key, &subject)
            .await
            .is_none()
        {
            return;
        }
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

pub(super) fn handle_conversation_invite_ack_signal(signal: PeerSignal) {
    let (manifest_key, owner_key, ack_sender_key) = match &signal {
        PeerSignal::ConversationInviteAck {
            manifest_key,
            inviter_key,
            invitee_key,
            ..
        } => (
            manifest_key.clone(),
            inviter_key.clone(),
            invitee_key.clone(),
        ),
        _ => return,
    };
    let epoch = session::current_epoch();
    let manifest_key_str = manifest_key.to_string();
    spawn(async move {
        if !session::is_current(epoch) {
            return;
        }
        let Some(ctx) = UserCtx::try_current() else {
            return;
        };
        let Ok(local_identity) = parse_record_key(ctx.dht_key.as_ref()) else {
            warn!(
                "Rejected conversation invite ack for {} because the local inviter identity is invalid",
                manifest_key_str,
            );
            return;
        };
        if local_identity != owner_key {
            warn!(
                "Rejected conversation invite ack for {} because it targeted inviter {} instead of {}",
                manifest_key_str, owner_key, local_identity,
            );
            return;
        }
        let subject = format!("conversation invite ack {manifest_key_str}");
        if verify_claimed_signal_identity(&signal, &ack_sender_key, &subject)
            .await
            .is_none()
        {
            return;
        }
        if !session::is_current(epoch) {
            return;
        }
        if let Err(e) =
            handle_conversation_invite_ack(manifest_key, owner_key, ack_sender_key).await
        {
            report_nonfatal("chat.signal", "Failed to handle conversation invite ack", e);
            report_overlay_error(
                "chat.signal",
                "Failed to acknowledge a delivered conversation invite.",
            );
        }
    });
}
