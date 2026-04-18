use std::{collections::HashSet, sync::Arc};

use anyhow::{Context, Result};
use dioxus::{logger::tracing::warn, prelude::*};
use veilid_core::RecordKey;

use crate::{
    CONVERSATION_META,
    chat::{
        conversation,
        feed::{FeedMessage, MessageKind, generate_msg_id},
        local_store, record,
        signal::{self, PeerSignal},
    },
    config,
    helpers::{async_utils::now_epoch_millis, store_lock::lock_store},
    models::pending_operation::OpType,
    session::epoch as session,
    storage::background_errors::report_nonfatal,
    user::ctx::UserCtx,
    veilid::core::parse_record_key,
};

#[derive(Clone, Copy)]
pub(super) struct MessageSendFlow {
    pub(super) messages: Signal<Vec<FeedMessage>>,
    pub(super) send_error: Signal<Option<String>>,
    pub(super) peer_keys: Signal<Vec<String>>,
    pub(super) send_message: Callback<String>,
}

/// Resolves all peer identity keys from the roster (everyone except self).
fn resolve_peer_keys(
    roster: &crate::chat::manifest::ConversationRoster,
    my_dht: &str,
) -> Vec<String> {
    roster
        .members
        .iter()
        .filter(|m| m.identity_key != my_dht)
        .map(|m| m.identity_key.clone())
        .collect()
}

/// Sends a signal to every peer concurrently. Fire-and-forget.
pub(super) fn signal_all_peers(peers: &[String], sig: &PeerSignal) {
    if peers.is_empty() {
        return;
    }
    let mut unique = Vec::with_capacity(peers.len());
    let mut seen = HashSet::with_capacity(peers.len());
    for peer in peers {
        if seen.insert(peer.as_str()) {
            unique.push(peer.clone());
        }
    }
    let sig = Arc::new(sig.clone());
    let total = unique.len();
    session::spawn_session_scoped(async move {
        let mut failed = 0u32;

        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut in_flight = tokio::task::JoinSet::new();
            for peer in unique {
                let sig = Arc::clone(&sig);
                in_flight.spawn(async move { signal::send_signal(&peer, sig.as_ref()).await });
                if in_flight.len() >= config::chat::MAX_SIGNAL_FANOUT
                    && let Some(result) = in_flight.join_next().await
                {
                    match result {
                        Ok(false) => failed += 1,
                        Err(e) => {
                            failed += 1;
                            report_nonfatal(
                                "chat.signal",
                                "Signal fanout worker failed",
                                format!("{e}"),
                            );
                        }
                        _ => {}
                    }
                }
            }
            while let Some(result) = in_flight.join_next().await {
                match result {
                    Ok(false) => failed += 1,
                    Err(e) => {
                        failed += 1;
                        report_nonfatal(
                            "chat.signal",
                            "Signal fanout worker failed",
                            format!("{e}"),
                        );
                    }
                    _ => {}
                }
            }
        }

        #[cfg(target_arch = "wasm32")]
        {
            for peer in unique {
                if !signal::send_signal(&peer, sig.as_ref()).await {
                    failed += 1;
                }
            }
        }

        if failed > 0 {
            report_nonfatal(
                "chat.signal",
                "Realtime delivery degraded",
                format!("{failed}/{total} peers unreachable — message queued for DHT sync"),
            );
        }
    });
}

/// Loads all messages for a conversation from local storage.
///
/// With SMPL records, all messages for a conversation are stored locally
/// under the manifest key. Remote feed changes are merged into this
/// single local page.
async fn load_all_feed_messages(manifest_key: &str) -> Result<Vec<FeedMessage>> {
    let conv = local_store::load(manifest_key).await?;
    let mut messages = conv.messages;
    messages.sort_by_key(|m| m.timestamp);
    Ok(messages)
}

/// Cold-start hydration: pull conversation data from DHT when the local
/// store has no cached conversation key (new device scenario).
/// Delegates to the shared [`record::hydrate_conversation`] function.
async fn hydrate_conversation_from_dht(
    manifest_key: RecordKey,
    manifest_key_str: &str,
    ctx: &UserCtx,
) -> Result<local_store::LocalConversation> {
    let kp = ctx.keypair.as_ref().context("No keypair")?;
    record::hydrate_conversation(
        manifest_key,
        manifest_key_str,
        ctx.account_id.as_ref(),
        &ctx.dht_key,
        kp,
    )
    .await
}

fn rollback_optimistic_message(
    messages: &mut Signal<Vec<FeedMessage>>,
    msg: &FeedMessage,
    epoch: u64,
) {
    if !session::is_current(epoch) {
        return;
    }
    let mut current = messages.write();
    if current.last().is_some_and(|m| m.msg_id == msg.msg_id) {
        current.pop();
    } else {
        current.retain(|m| m.msg_id != msg.msg_id);
    }
}

/// Clears the unread count for a conversation in the local `ConversationIndex`.
async fn clear_unread_for_conversation(conv_key: &str) {
    conversation::mutate_entry(conv_key, |entry| {
        if entry.unread_count == 0 {
            return false;
        }
        entry.unread_count = 0;
        true
    })
    .await;
}

async fn hydrate_or_refresh_roster(
    ck: &str,
    identity: Option<&UserCtx>,
    epoch: u64,
    peer_keys: &mut Signal<Vec<String>>,
) -> bool {
    let Some(ctx) = identity else {
        return false;
    };
    if ctx.keypair.is_none() || !session::is_current(epoch) {
        return false;
    }
    let guard = session::SessionGuard::capture();
    let Ok(manifest_key) = parse_record_key(ck) else {
        return false;
    };

    let loaded_conv = local_store::load(ck).await;
    let use_hydration = match loaded_conv {
        Ok(conv) if conv.has_conv_key() => {
            let secret = conv.conv_secret();
            if let Ok(roster) = record::load_roster(manifest_key.clone(), &secret).await {
                if !guard.is_current() || !session::is_current(epoch) {
                    return false;
                }
                let resolved = resolve_peer_keys(&roster, &ctx.dht_key);
                peer_keys.set(resolved);
                let mut updated = conv;
                updated.roster = roster;
                if let Err(e) = local_store::save(ck, &updated).await {
                    report_nonfatal("chat.hooks", "Failed to save roster locally", e);
                }
            }
            false
        }
        Ok(_) => true,
        Err(e) => {
            report_nonfatal(
                "chat.hooks",
                "Failed to load local conversation before hydration",
                format!("{ck}: {e}"),
            );
            true
        }
    };

    if !guard.is_current() || !session::is_current(epoch) {
        return false;
    }

    if use_hydration {
        match hydrate_conversation_from_dht(manifest_key, ck, ctx).await {
            Ok(conv) => {
                if !guard.is_current() || !session::is_current(epoch) {
                    return false;
                }
                let resolved = resolve_peer_keys(&conv.roster, &ctx.dht_key);
                peer_keys.set(resolved);
            }
            Err(e) => report_nonfatal(
                "chat.hooks",
                "Cold-start hydration failed",
                format!("{ck}: {e}"),
            ),
        }
    }

    let ck_for_unread = ck.to_string();
    session::spawn_session_scoped(async move {
        clear_unread_for_conversation(&ck_for_unread).await;
    });

    use_hydration
}

/// Initial message load: load all feeds, eagerly load roster, and resolve
/// the contact's DHT key from the roster into a cached signal.
async fn load_and_set_messages(
    key_memo: Memo<String>,
    identity_memo: Memo<Option<UserCtx>>,
    mut messages: Signal<Vec<FeedMessage>>,
    mut peer_keys: Signal<Vec<String>>,
) {
    let ck = key_memo();
    let identity = identity_memo();
    let epoch = session::current_epoch();

    let mut loaded_messages = match load_all_feed_messages(&ck).await {
        Ok(cached) => Some(cached),
        Err(e) => {
            report_nonfatal("chat.hooks", "Failed to load initial feed messages", e);
            None
        }
    };

    if let Some(cached) = loaded_messages.as_ref()
        && !cached.is_empty()
        && session::is_current(epoch)
    {
        messages.set(cached.clone());
    }

    let should_reload_messages =
        if hydrate_or_refresh_roster(&ck, identity.as_ref(), epoch, &mut peer_keys).await {
            true
        } else {
            loaded_messages.is_none()
        };

    if should_reload_messages {
        match load_all_feed_messages(&ck).await {
            Ok(msgs) => loaded_messages = Some(msgs),
            Err(e) => {
                report_nonfatal("chat.hooks", "Failed to load feed messages", e);
                loaded_messages = None;
            }
        }
    }

    if let Some(msgs) = loaded_messages
        && session::is_current(epoch)
    {
        let last_ts = msgs.last().map_or(0, |m| m.timestamp);
        messages.set(msgs);
        if last_ts > 0
            && let Ok(conv_dht_key) = parse_record_key(&ck)
            && identity.is_some()
        {
            let peers = peer_keys.peek();
            if let Some(sender_identity) = identity
                .as_ref()
                .and_then(|ctx| parse_record_key(&ctx.dht_key).ok())
            {
                let sig = PeerSignal::ReadUpTo {
                    conv_key: conv_dht_key,
                    sender_identity: Some(sender_identity),
                    timestamp: last_ts,
                    proof: None,
                };
                signal_all_peers(peers.as_slice(), &sig);
            }
        }
    }

    if session::is_current(epoch) {
        CONVERSATION_META
            .write()
            .entry(Arc::from(&*ck))
            .or_default();
    }
}

/// Enqueue feed sync and signal peers if successful.
async fn enqueue_and_signal(
    ck: &str,
    my_member_subkey: u32,
    peers: &[String],
    send_error: &mut Signal<Option<String>>,
) {
    let enqueue_ok = if let Some(ctx) = UserCtx::try_current() {
        match ctx.enqueue_for_target(OpType::ConvFeedSync, ck).await {
            Ok(()) => true,
            Err(e) => {
                report_nonfatal("chat.hooks", "Failed to enqueue conv feed sync", e);
                send_error.set(Some(
                    "Message saved locally, but sync is delayed. It will retry automatically."
                        .to_string(),
                ));
                false
            }
        }
    } else {
        false
    };

    if enqueue_ok
        && let Ok(conv_dht_key) = parse_record_key(ck)
        && let Some(sender_identity) =
            UserCtx::try_current().and_then(|c| parse_record_key(&c.dht_key).ok())
    {
        signal_all_peers(
            peers,
            &PeerSignal::StopTyping {
                conv_key: conv_dht_key.clone(),
                sender_identity: sender_identity.clone(),
                proof: None,
            },
        );
        signal_all_peers(
            peers,
            &PeerSignal::NewData {
                conv_key: conv_dht_key,
                sender_identity: Some(sender_identity),
                member_subkey: my_member_subkey,
                proof: None,
            },
        );
    }
}

/// Send a message: append to local page keyed by manifest key, enqueue for DHT sync.
async fn do_send_message(
    ck: &str,
    identity: Option<UserCtx>,
    epoch: u64,
    messages: &mut Signal<Vec<FeedMessage>>,
    send_error: &mut Signal<Option<String>>,
    text: Arc<str>,
    peers: Vec<String>,
) {
    let Some(UserCtx {
        ref username,
        ref dht_key,
        ..
    }) = identity
    else {
        return;
    };

    let _guard = lock_store(ck.as_bytes()).await;

    let mut conv = match local_store::load(ck).await {
        Ok(conv) => conv,
        Err(e) => {
            report_nonfatal(
                "chat.hooks",
                "Failed to load conversation before send",
                format!("{ck}: {e}"),
            );
            send_error.set(Some(
                "Conversation could not be loaded. Please reopen it and try again.".to_string(),
            ));
            return;
        }
    };
    if !conv.has_conv_key() {
        warn!("Cannot send message: conversation key not initialized for {ck}");
        send_error.set(Some(
            "Conversation key is not ready yet. Please wait and try again.".to_string(),
        ));
        return;
    }
    let Some(my_member_subkey) = conv
        .roster
        .members
        .iter()
        .position(|m| m.identity_key == dht_key.as_ref())
        .map(record::member_feed_subkey)
    else {
        warn!("Cannot send NewData nudge: sender not found in roster for {ck}");
        send_error.set(Some(
            "Unable to send in this conversation right now. Please reopen it and try again."
                .to_string(),
        ));
        return;
    };

    let mut meta = conv.my_feed_meta.clone();
    let mut page = conv.as_message_page();

    let next_seq = meta.last_seq + 1;
    let timestamp = now_epoch_millis();
    let msg = FeedMessage {
        seq: next_seq,
        sender_username: username.to_string(),
        content: text.to_string(),
        timestamp,
        kind: MessageKind::Text,
        msg_id: generate_msg_id(),
    };

    page.add_message(msg.clone());
    meta.last_seq = next_seq;
    meta.last_message_at = timestamp;

    if session::is_current(epoch) {
        messages.write().push(msg.clone());
    }

    conv.messages = page.messages;
    conv.my_feed_meta = meta;
    if let Err(e) = local_store::save(ck, &conv).await {
        rollback_optimistic_message(messages, &msg, epoch);
        report_nonfatal("chat.hooks", "Failed to save conversation locally", e);
        send_error.set(Some(
            "Message could not be saved locally. Please try again.".to_string(),
        ));
        return;
    }

    enqueue_and_signal(ck, my_member_subkey, &peers, send_error).await;

    conversation::update_conversation_preview(ck, text.as_ref(), timestamp, None).await;
}

fn use_initial_messages_load(
    key_memo: Memo<String>,
    identity_memo: Memo<Option<UserCtx>>,
    messages: Signal<Vec<FeedMessage>>,
    peer_keys: Signal<Vec<String>>,
) {
    use_resource(move || load_and_set_messages(key_memo, identity_memo, messages, peer_keys));
}

fn use_message_reload_on_meta_change(
    key_memo: Memo<String>,
    identity_memo: Memo<Option<UserCtx>>,
    mut messages: Signal<Vec<FeedMessage>>,
    mut peer_keys: Signal<Vec<String>>,
) {
    let meta_version = use_memo(move || {
        CONVERSATION_META
            .read()
            .get(key_memo().as_str())
            .map(|snap| (snap.read_up_to, snap.read_at, snap.last_feed_update))
    });

    use_effect(move || {
        meta_version();
        let ck = key_memo();
        let identity = identity_memo();
        let epoch = session::current_epoch();
        session::spawn_session_scoped(async move {
            if let Ok(conv) = local_store::load(&ck).await {
                let my_dht = identity.as_ref().map_or("", |id| id.dht_key.as_ref());
                let resolved = resolve_peer_keys(&conv.roster, my_dht);
                if session::is_current(epoch) {
                    peer_keys.set(resolved);
                }
            }

            match load_all_feed_messages(&ck).await {
                Ok(msgs) => {
                    if session::is_current(epoch) {
                        messages.set(msgs);
                    }
                }
                Err(e) => report_nonfatal("chat.hooks", "Failed to reload feed messages", e),
            }
        });
    });
}

fn use_send_message_action(
    key_memo: Memo<String>,
    identity_memo: Memo<Option<UserCtx>>,
    mut messages: Signal<Vec<FeedMessage>>,
    mut send_error: Signal<Option<String>>,
    peer_keys: Signal<Vec<String>>,
) -> Callback<String> {
    Callback::new(move |text: String| {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        let text: Arc<str> = Arc::from(trimmed);

        let ck = key_memo();
        let identity = identity_memo();
        let epoch = session::current_epoch();
        let peers = peer_keys.peek().clone();

        session::spawn_session_scoped(async move {
            do_send_message(
                &ck,
                identity,
                epoch,
                &mut messages,
                &mut send_error,
                text,
                peers,
            )
            .await;
        });
    })
}

pub(super) fn use_messages_send_flow(
    key_memo: Memo<String>,
    identity_memo: Memo<Option<UserCtx>>,
) -> MessageSendFlow {
    let messages = use_signal(Vec::<FeedMessage>::new);
    let send_error = use_signal(|| None::<String>);
    let peer_keys = use_signal(Vec::<String>::new);

    use_initial_messages_load(key_memo, identity_memo, messages, peer_keys);
    use_message_reload_on_meta_change(key_memo, identity_memo, messages, peer_keys);
    let send_message =
        use_send_message_action(key_memo, identity_memo, messages, send_error, peer_keys);

    MessageSendFlow {
        messages,
        send_error,
        peer_keys,
        send_message,
    }
}
