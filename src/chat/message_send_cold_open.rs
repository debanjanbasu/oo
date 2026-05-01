use std::sync::Arc;

use dioxus::prelude::*;
use tokio::sync::Semaphore;
use veilid_core::{RecordKey, SharedSecret};

use crate::{
    chat::{
        conversation,
        feed::{FeedMessage, ParticipantFeedMeta},
        local_store,
        record::{
            self,
            hydration::{backfill_conversation_archives, hydrate_conversation_heads},
        },
        signal::PeerSignal,
    },
    config,
    session::epoch as session,
    storage::background_errors::report_nonfatal,
    user::ctx::UserCtx,
    veilid::core::parse_record_key,
};

use super::{
    ConversationLoadState, clear_unread_for_conversation, load_all_feed_messages,
    resolve_peer_keys, signal_all_peers,
};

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

    /// Combined session + conversation guard — returns `true` when the session
    /// is still live and we're still looking at `ck`.
    fn still_active(self, ck: &str, epoch: u64, guard: &session::SessionGuard) -> bool {
        guard.is_current() && self.is_current(ck, epoch)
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

fn has_archive_backfill(feed_metas: &[Option<ParticipantFeedMeta>]) -> bool {
    feed_metas
        .iter()
        .flatten()
        .any(|feed_meta| !feed_meta.archive_key.is_empty())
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
                if !signals.still_active(&conversation_key, epoch, &guard) {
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
                if !signals.still_active(&conversation_key, epoch, &guard) {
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
    if signals.still_active(ck, epoch, guard) {
        signals
            .peer_keys
            .set(resolve_peer_keys(&conv.roster, &ctx.dht_key));
    }
    let secret = conv.conv_secret();
    match record::load_roster(manifest_key.clone(), &secret).await {
        Ok(roster) => {
            if !signals.still_active(ck, epoch, guard) {
                return;
            }
            signals
                .peer_keys
                .set(resolve_peer_keys(&roster, &ctx.dht_key));
            let mut updated = conv;
            updated.roster = roster;
            crate::nonfatal!("chat.hooks", "Failed to save roster locally", local_store::save(ck, updated).await);
        }
        Err(e) => report_nonfatal("chat.cold_open", "Failed to load roster from DHT during cold-open", e),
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
    if !signals.still_active(ck, epoch, guard) {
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
            if !signals.still_active(ck, epoch, guard) {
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
            if !signals.still_active(ck, epoch, guard) {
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
pub(super) async fn load_and_set_messages(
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
                sender_identity,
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
