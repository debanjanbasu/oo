use std::{collections::HashSet, sync::Arc};

use anyhow::Result;
use dioxus::{logger::tracing::warn, prelude::*};
use tokio::sync::Semaphore;
use veilid_core::{RecordKey, SharedSecret};

use crate::{
    CONVERSATION_META,
    chat::{
        conversation,
        feed::{
            FeedMessage, MessageKind, ParticipantFeedMeta, generate_msg_id, message_sort_key,
            record_chat_sample,
        },
        local_store,
        record::{
            self,
            hydration::{backfill_conversation_archives, hydrate_conversation_heads},
        },
        signal::{self, PeerSignal},
    },
    config,
    helpers::{
        async_utils::now_epoch_millis, bounded_concurrency::map_bounded, store_lock::lock_store,
    },
    models::pending_operation::OpType,
    session::epoch as session,
    storage::background_errors::report_nonfatal,
    user::ctx::UserCtx,
    veilid::core::parse_record_key,
};

#[derive(Clone, Default, PartialEq, Eq)]
pub struct ConversationLoadState {
    pub loading_head: bool,
    pub loading_history: bool,
    pub error: Option<String>,
}

#[derive(Clone, Copy)]
pub(super) struct MessageSendFlow {
    pub(super) messages: Signal<Vec<FeedMessage>>,
    pub(super) send_error: Signal<Option<String>>,
    pub(super) peer_keys: Signal<Vec<String>>,
    pub(super) load_state: Signal<ConversationLoadState>,
    pub(super) send_message: Callback<String>,
}

/// Resolves all peer identity keys from the roster (everyone except self).
pub(super) fn resolve_peer_keys(
    roster: &crate::chat::manifest::ConversationRoster,
    my_dht: &str,
) -> Vec<String> {
    roster
        .members
        .iter()
        .filter(|member| member.identity_key != my_dht)
        .map(|member| member.identity_key.clone())
        .collect()
}

pub(super) async fn load_peer_keys_for_conversation(ck: &str, my_dht: &str) -> Vec<String> {
    match local_store::load(ck).await {
        Ok(conv) => resolve_peer_keys(&conv.roster, my_dht),
        Err(e) => {
            report_nonfatal(
                "chat.hooks",
                "Failed to load conversation while resolving peer keys",
                format!("{ck}: {e}"),
            );
            Vec::new()
        }
    }
}

#[derive(Clone, Copy)]
struct OpenSignals {
    current_key: Signal<String>,
    messages: Signal<Vec<FeedMessage>>,
    peer_keys: Signal<Vec<String>>,
    load_state: Signal<ConversationLoadState>,
}

impl OpenSignals {
    fn is_current(self, ck: &str, epoch: u64) -> bool {
        session::is_current(epoch) && self.current_key.peek().as_str() == ck
    }
}

struct ColdOpenBackfill {
    conversation_key: String,
    account_id: String,
    feed_metas: Vec<Option<ParticipantFeedMeta>>,
    secret: SharedSecret,
    epoch: u64,
    signals: OpenSignals,
    guard: session::SessionGuard,
}

fn key_is_current(current_key: &Signal<String>, ck: &str, epoch: u64) -> bool {
    session::is_current(epoch) && current_key.peek().as_str() == ck
}

fn has_archive_backfill(feed_metas: &[Option<ParticipantFeedMeta>]) -> bool {
    feed_metas
        .iter()
        .flatten()
        .any(|feed_meta| !feed_meta.archive_key.is_empty())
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
    let total = unique.len();
    let sig = sig.clone();
    session::spawn_session_scoped(async move {
        let Some(message) = signal::prepare_signal_bytes(&sig).await else {
            return;
        };
        let (results, dropped) = map_bounded(unique, config::chat::MAX_SIGNAL_FANOUT, {
            let message = Arc::clone(&message);
            move |peer| {
                let message = Arc::clone(&message);
                async move { signal::send_prepared_signal(&peer, message).await }
            }
        })
        .await;
        let mut failed = 0u32;
        for delivered in results {
            if !delivered {
                failed += 1;
            }
        }
        if dropped > 0 {
            failed = failed.saturating_add(u32::try_from(dropped).unwrap_or(u32::MAX));
            report_nonfatal(
                "chat.signal",
                "Signal fanout worker dropped before completion",
                format!("dropped={dropped}"),
            );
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
    Ok(local_store::load(manifest_key).await?.messages)
}

fn insert_sorted_message(messages: &mut Vec<FeedMessage>, msg: FeedMessage) {
    let sort_key = message_sort_key(&msg);
    let insert_at = messages.partition_point(|current| message_sort_key(current) <= sort_key);
    if insert_at == messages.len() {
        messages.push(msg);
    } else {
        messages.insert(insert_at, msg);
    }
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

fn spawn_cold_open_backfill(backfill: ColdOpenBackfill) {
    let ColdOpenBackfill {
        conversation_key,
        account_id,
        feed_metas,
        secret,
        epoch,
        mut signals,
        guard,
    } = backfill;
    session::spawn_session_scoped(async move {
        match backfill_conversation_archives(
            account_id,
            conversation_key.clone(),
            feed_metas,
            secret,
            Some(guard.clone()),
        )
        .await
        {
            Ok(changed) => {
                if !guard.is_current() || !signals.is_current(&conversation_key, epoch) {
                    return;
                }
                signals.load_state.with_mut(|state| {
                    state.loading_head = false;
                    state.loading_history = false;
                    state.error = None;
                });
                if changed {
                    conversation::touch_last_feed_update(&conversation_key);
                }
            }
            Err(e) => {
                if !guard.is_current() || !signals.is_current(&conversation_key, epoch) {
                    return;
                }
                report_nonfatal(
                    "chat.hooks",
                    "Failed to backfill conversation archives",
                    format!("{conversation_key}: {e}"),
                );
                signals.load_state.set(ConversationLoadState {
                    loading_head: false,
                    loading_history: false,
                    error: Some(
                        "Older messages could not be loaded right now. New messages will still sync."
                            .to_string(),
                    ),
                });
            }
        }
    });
}

async fn refresh_local_roster(
    ck: &str,
    ctx: &UserCtx,
    manifest_key: &RecordKey,
    conv: local_store::LocalConversation,
    epoch: u64,
    mut signals: OpenSignals,
    guard: &session::SessionGuard,
) {
    if guard.is_current() && signals.is_current(ck, epoch) {
        signals
            .peer_keys
            .set(resolve_peer_keys(&conv.roster, &ctx.dht_key));
    }
    let secret = conv.conv_secret();
    if let Ok(roster) = record::load_roster(manifest_key.clone(), &secret).await {
        if !guard.is_current() || !signals.is_current(ck, epoch) {
            return;
        }
        signals
            .peer_keys
            .set(resolve_peer_keys(&roster, &ctx.dht_key));
        let mut updated = conv;
        updated.roster = roster;
        if let Err(e) = local_store::save(ck, updated).await {
            report_nonfatal("chat.hooks", "Failed to save roster locally", e);
        }
    }
}

async fn hydrate_cold_open_conversation(
    ck: &str,
    ctx: &UserCtx,
    manifest_key: RecordKey,
    epoch: u64,
    mut signals: OpenSignals,
    guard: &session::SessionGuard,
) {
    if !guard.is_current() || !signals.is_current(ck, epoch) {
        return;
    }
    signals.load_state.set(ConversationLoadState {
        loading_head: true,
        loading_history: false,
        error: None,
    });
    let Some(keypair) = ctx.keypair.as_ref() else {
        return;
    };
    let budget = Arc::new(Semaphore::new(config::chat::MAX_HYDRATE_CONCURRENCY));
    match hydrate_conversation_heads(
        manifest_key,
        ck,
        ctx.account_id.as_ref(),
        &ctx.dht_key,
        keypair,
        &budget,
    )
    .await
    {
        Ok(hydrated) => {
            if !guard.is_current() || !signals.is_current(ck, epoch) {
                return;
            }
            signals
                .peer_keys
                .set(resolve_peer_keys(&hydrated.conv.roster, &ctx.dht_key));
            signals.messages.set(hydrated.conv.messages.clone());
            let history_loading = has_archive_backfill(&hydrated.feed_metas);
            signals.load_state.set(ConversationLoadState {
                loading_head: false,
                loading_history: history_loading,
                error: None,
            });
            if history_loading {
                spawn_cold_open_backfill(ColdOpenBackfill {
                    conversation_key: ck.to_string(),
                    account_id: ctx.account_id.to_string(),
                    feed_metas: hydrated.feed_metas,
                    secret: hydrated.conv.conv_secret(),
                    epoch,
                    signals,
                    guard: guard.clone(),
                });
            }
        }
        Err(e) => {
            report_nonfatal(
                "chat.hooks",
                "Cold-start hydration failed",
                format!("{ck}: {e}"),
            );
            if !guard.is_current() || !signals.is_current(ck, epoch) {
                return;
            }
            signals.load_state.set(ConversationLoadState {
                loading_head: false,
                loading_history: false,
                error: Some(
                    "Conversation could not be loaded. Please reopen it and try again.".to_string(),
                ),
            });
        }
    }
}

async fn hydrate_or_refresh_roster(
    ck: &str,
    identity: Option<&UserCtx>,
    epoch: u64,
    signals: OpenSignals,
) {
    let Some(ctx) = identity else {
        return;
    };
    if ctx.keypair.is_none() || !signals.is_current(ck, epoch) {
        return;
    }
    let guard = session::SessionGuard::capture();
    let Ok(manifest_key) = parse_record_key(ck) else {
        return;
    };

    match local_store::load(ck).await {
        Ok(conv) if conv.has_conv_key() => {
            refresh_local_roster(ck, ctx, &manifest_key, conv, epoch, signals, &guard).await;
        }
        loaded_conv => {
            if let Err(e) = loaded_conv.as_ref() {
                report_nonfatal(
                    "chat.hooks",
                    "Failed to load local conversation before hydration",
                    format!("{ck}: {e}"),
                );
            }
            hydrate_cold_open_conversation(ck, ctx, manifest_key, epoch, signals, &guard).await;
        }
    }

    let ck_for_unread = ck.to_string();
    session::spawn_session_scoped(async move {
        clear_unread_for_conversation(&ck_for_unread).await;
    });
}

/// Initial message load: load all feeds, eagerly load roster, and resolve
/// the contact's DHT key from the roster into a cached signal.
async fn load_and_set_messages(
    key_memo: Memo<String>,
    identity_memo: Memo<Option<UserCtx>>,
    current_key: Signal<String>,
    messages: Signal<Vec<FeedMessage>>,
    peer_keys: Signal<Vec<String>>,
    load_state: Signal<ConversationLoadState>,
) {
    let ck = key_memo();
    let identity = identity_memo();
    let epoch = session::current_epoch();
    let mut signals = OpenSignals {
        current_key,
        messages,
        peer_keys,
        load_state,
    };

    let mut loaded_messages = match load_all_feed_messages(&ck).await {
        Ok(cached) => Some(cached),
        Err(e) => {
            report_nonfatal("chat.hooks", "Failed to load initial feed messages", e);
            None
        }
    };

    if let Some(cached) = loaded_messages.as_ref()
        && !cached.is_empty()
        && signals.is_current(&ck, epoch)
    {
        signals.messages.set(cached.clone());
    }

    hydrate_or_refresh_roster(&ck, identity.as_ref(), epoch, signals).await;

    if loaded_messages.as_ref().is_none_or(Vec::is_empty) {
        match load_all_feed_messages(&ck).await {
            Ok(msgs) => loaded_messages = Some(msgs),
            Err(e) => {
                report_nonfatal("chat.hooks", "Failed to load feed messages", e);
                loaded_messages = None;
            }
        }
    }

    if let Some(msgs) = loaded_messages
        && signals.is_current(&ck, epoch)
    {
        let last_ts = msgs.last().map_or(0, |message| message.timestamp);
        signals.messages.set(msgs);
        if last_ts > 0
            && let Ok(conv_dht_key) = parse_record_key(&ck)
            && let Some(sender_identity) = identity
                .as_ref()
                .and_then(|ctx| parse_record_key(&ctx.dht_key).ok())
        {
            let peers = signals.peer_keys.peek();
            let sig = PeerSignal::ReadUpTo {
                conv_key: conv_dht_key,
                sender_identity: Some(sender_identity),
                timestamp: last_ts,
                proof: None,
            };
            signal_all_peers(peers.as_slice(), &sig);
        }
    }

    if signals.is_current(&ck, epoch) {
        conversation::ensure_meta_entry(&ck);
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
) {
    let Some(UserCtx {
        ref username,
        ref dht_key,
        ..
    }) = identity
    else {
        return;
    };

    let (my_member_subkey, peers, timestamp) = {
        let guard = lock_store(ck.as_bytes()).await;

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
        let peers = resolve_peer_keys(&conv.roster, dht_key.as_ref());
        let Some(my_member_subkey) = conv
            .roster
            .members
            .iter()
            .position(|member| member.identity_key == dht_key.as_ref())
            .map(record::member_feed_subkey)
        else {
            warn!("Cannot send NewData nudge: sender not found in roster for {ck}");
            send_error.set(Some(
                "Unable to send in this conversation right now. Please reopen it and try again."
                    .to_string(),
            ));
            return;
        };

        let next_seq = conv.my_feed_meta.last_seq + 1;
        let timestamp = now_epoch_millis();
        let msg = FeedMessage {
            seq: next_seq,
            sender_username: username.to_string(),
            content: text.to_string(),
            timestamp,
            kind: MessageKind::Text,
            msg_id: generate_msg_id(),
        };
        record_chat_sample(username, text.as_ref());

        insert_sorted_message(&mut conv.messages, msg.clone());
        conv.my_feed_meta.last_seq = next_seq;
        conv.my_feed_meta.last_message_at = timestamp;

        if session::is_current(epoch) {
            let mut current = messages.write();
            insert_sorted_message(&mut current, msg.clone());
        }

        if let Err(e) = local_store::save(ck, conv).await {
            rollback_optimistic_message(messages, &msg, epoch);
            report_nonfatal("chat.hooks", "Failed to save conversation locally", e);
            send_error.set(Some(
                "Message could not be saved locally. Please try again.".to_string(),
            ));
            return;
        }

        drop(guard);
        (my_member_subkey, peers, timestamp)
    };

    enqueue_and_signal(ck, my_member_subkey, &peers, send_error).await;

    conversation::update_conversation_preview(ck, text.as_ref(), timestamp, None).await;
}

fn use_initial_messages_load(
    key_memo: Memo<String>,
    identity_memo: Memo<Option<UserCtx>>,
    current_key: Signal<String>,
    messages: Signal<Vec<FeedMessage>>,
    peer_keys: Signal<Vec<String>>,
    load_state: Signal<ConversationLoadState>,
) {
    use_resource(move || {
        load_and_set_messages(
            key_memo,
            identity_memo,
            current_key,
            messages,
            peer_keys,
            load_state,
        )
    });
}

fn use_message_reload_on_meta_change(
    key_memo: Memo<String>,
    identity_memo: Memo<Option<UserCtx>>,
    current_key: Signal<String>,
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
                if key_is_current(&current_key, &ck, epoch) {
                    peer_keys.set(resolved);
                }
            }

            match load_all_feed_messages(&ck).await {
                Ok(msgs) => {
                    if key_is_current(&current_key, &ck, epoch) {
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

        session::spawn_session_scoped(async move {
            do_send_message(&ck, identity, epoch, &mut messages, &mut send_error, text).await;
        });
    })
}

pub(super) fn use_messages_send_flow(
    key_memo: Memo<String>,
    identity_memo: Memo<Option<UserCtx>>,
) -> MessageSendFlow {
    let initial_key = key_memo();
    let mut current_key = use_signal(|| initial_key);
    let mut messages = use_signal(Vec::<FeedMessage>::new);
    let mut send_error = use_signal(|| None::<String>);
    let mut peer_keys = use_signal(Vec::<String>::new);
    let mut load_state = use_signal(ConversationLoadState::default);

    use_effect(move || {
        let key = key_memo();
        if current_key.peek().as_str() == key.as_str() {
            return;
        }
        current_key.set(key);
        messages.set(Vec::new());
        send_error.set(None);
        peer_keys.set(Vec::new());
        load_state.set(ConversationLoadState::default());
    });

    use_initial_messages_load(
        key_memo,
        identity_memo,
        current_key,
        messages,
        peer_keys,
        load_state,
    );
    use_message_reload_on_meta_change(key_memo, identity_memo, current_key, messages, peer_keys);
    let send_message = use_send_message_action(key_memo, identity_memo, messages, send_error);

    MessageSendFlow {
        messages,
        send_error,
        peer_keys,
        load_state,
        send_message,
    }
}
