//! Conversation and group membership models.

use std::{
    collections::{HashMap, HashSet, hash_map},
    sync::{Arc, LazyLock, Mutex, PoisonError},
};

use anyhow::Result;
use autosurgeon::{Hydrate, Reconcile};
use dioxus::prelude::{GlobalSignal, Signal};

use crate::{
    CONVERSATION_META,
    chat::feed::MessagePage,
    config,
    helpers::{
        async_utils::now_epoch_millis,
        capnp::{pack, unpack},
    },
    models::{generated::chat_capnp, pending_operation::OpType},
    storage::{
        background_errors::report_nonfatal,
        store_trait::{CrdtModel, impl_crdt_model},
    },
    sync::mutate::MutationResult,
    user::ctx::UserCtx,
};

/// Lightweight reactive generation counter bumped ONLY when typing state changes.
/// Subscribers to this signal are NOT triggered by read-receipt or feed-update writes
/// to `CONVERSATION_META`, eliminating cross-concern fan-out.
pub static TYPING_GENERATION: GlobalSignal<u64> = Signal::global(|| 0);

/// Per-conversation monotonic version counter. Non-reactive — used as a cheap
/// short-circuit inside `use_typing_state` so that a typing update for
/// conversation A does not cause conversation B's memo to re-evaluate.
static TYPING_VERSIONS: LazyLock<Mutex<HashMap<Arc<str>, u64>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Returns the current typing version for a specific conversation key.
/// Used by `use_typing_state` to detect whether THIS conversation's typing
/// state actually changed, avoiding re-evaluation from other conversations.
pub fn typing_version_for(conv_key: &str) -> u64 {
    TYPING_VERSIONS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(conv_key)
        .copied()
        .unwrap_or(0)
}

/// Lightweight snapshot of conversation metadata for the `CONVERSATION_META`
/// global signal. Replaces anonymous `(u64, u64, u64)` tuples with named fields.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConversationMetaSnapshot {
    /// Timestamp when the remote user started typing (0 = not typing).
    pub typing_at: u64,
    /// Timestamp up to which the remote user has read our messages.
    pub read_up_to: u64,
    /// Timestamp when `read_up_to` was last updated by the remote user.
    pub read_at: u64,
    /// Bumped when new messages are merged from a remote feed, so the
    /// conversation-view `meta_version` memo triggers a message refresh.
    pub last_feed_update: u64,
    /// Number of peers currently typing. `StopTyping` only clears
    /// `typing_at` when this drops to zero, preventing one peer's stop
    /// from cancelling another peer's indicator in group chat.
    pub typers_count: u32,
    /// Peer identity keys currently typing in this conversation.
    pub typing_peers: HashSet<Arc<str>>,
}

static CONVERSATION_LIST_VERSION: GlobalSignal<u64> = Signal::global(|| 0);

/// Reactive token watched by `ChatList`; only list-visible entry mutations bump it.
pub fn conversation_list_version() -> u64 {
    CONVERSATION_LIST_VERSION()
}

/// Bumps the chat-list invalidation token for list-visible mutations only.
/// Do not call this for typing/read-state or other metadata-only updates.
pub fn bump_conversation_list_version() {
    CONVERSATION_LIST_VERSION.with_mut(|version| {
        *version = version.wrapping_add(1);
    });
}

pub fn ensure_meta_entry(conv_key: &str) {
    CONVERSATION_META.with_mut(|map| {
        map.entry(Arc::from(conv_key)).or_default();
    });
}

pub fn clear_meta_entry(conv_key: &str) {
    CONVERSATION_META.write().remove(conv_key);
}

pub fn clear_all_meta_entries() {
    CONVERSATION_META.write().clear();
}

pub fn touch_last_feed_update(conv_key: &str) {
    CONVERSATION_META.with_mut(|map| {
        map.entry(Arc::from(conv_key)).or_default().last_feed_update = now_epoch_millis();
    });
}

pub fn apply_typing_from_peer(conv_key: Arc<str>, peer: Arc<str>, now: u64) {
    CONVERSATION_META.with_mut(|map| {
        let entry = map.entry(conv_key.clone()).or_default();
        if entry.typing_at > 0 && now.saturating_sub(entry.typing_at) > config::typing::STALE_MS {
            entry.typing_peers.clear();
        }
        entry.typing_peers.insert(peer);
        entry.typers_count = u32::try_from(entry.typing_peers.len()).unwrap_or(u32::MAX);
        entry.typing_at = now;
    });
    // Bump per-conversation version + global generation so only typing
    // subscribers (not feed/read-receipt consumers) re-evaluate.
    TYPING_VERSIONS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry(conv_key)
        .and_modify(|v| *v = v.wrapping_add(1))
        .or_insert(1);
    TYPING_GENERATION.with_mut(|g| *g = g.wrapping_add(1));
}

pub fn clear_typing_from_peer(conv_key: &str, peer: &str) {
    let changed = CONVERSATION_META.with_mut(|map| {
        let Some(entry) = map.get_mut(conv_key) else {
            return false;
        };
        if entry.typing_peers.is_empty() || !entry.typing_peers.remove(peer) {
            return false;
        }
        entry.typers_count = u32::try_from(entry.typing_peers.len()).unwrap_or(u32::MAX);
        if entry.typers_count == 0 {
            entry.typing_at = 0;
        }
        true
    });
    if changed {
        TYPING_VERSIONS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(Arc::from(conv_key))
            .and_modify(|v| *v = v.wrapping_add(1))
            .or_insert(1);
        TYPING_GENERATION.with_mut(|g| *g = g.wrapping_add(1));
    }
}

pub fn update_remote_read_up_to(conv_key: &str, timestamp: u64) {
    CONVERSATION_META.with_mut(|map| {
        let Some(entry) = map.get_mut(conv_key) else {
            return;
        };
        if timestamp <= entry.read_up_to {
            return;
        }
        let now = now_epoch_millis();
        let max_allowed = now + 60_000;
        entry.read_up_to = timestamp.min(max_allowed);
        entry.read_at = now;
    });
}

/// An entry in the conversation index.
#[derive(Debug, Clone, PartialEq, Eq, Reconcile, Hydrate)]
pub struct ConversationEntry {
    pub conversation_record_key: String,
    pub contact_username: String,
    pub title: String,
    pub last_message_preview: String,
    pub last_message_at: u64,
    pub unread_count: u32,
}

impl ConversationEntry {
    pub fn new(conversation_key: &str, contact: &str, title: &str) -> Self {
        Self {
            conversation_record_key: conversation_key.to_string(),
            contact_username: contact.to_string(),
            title: title.to_string(),
            last_message_preview: String::new(),
            last_message_at: 0,
            unread_count: 0,
        }
    }
}

/// Index of all conversations (stored in conversations child record, subkey 0).
#[derive(Debug, Clone, Default, Reconcile, Hydrate)]
pub struct ConversationIndex {
    pub conversations: HashMap<String, ConversationEntry>,
    pub last_updated: u64,
}

impl ConversationIndex {
    pub fn add_entry(&mut self, entry: ConversationEntry) {
        let key = entry.conversation_record_key.clone();
        if let hash_map::Entry::Vacant(vacant) = self.conversations.entry(key) {
            self.last_updated = now_epoch_millis();
            vacant.insert(entry);
        }
    }

    pub async fn persist_and_sync(&self, ctx: &UserCtx) -> Result<()> {
        <Self as CrdtModel>::persist_and_sync(self, ctx).await
    }
}

const SCHEMA_VERSION: u32 = 1;

fn pack_conversation_index(index: &ConversationIndex) -> Result<Vec<u8>> {
    pack::<chat_capnp::ConversationIndex>(|mut root| {
        root.schema_version().set(SCHEMA_VERSION);
        root.last_updated().set(index.last_updated);
        // SAFETY: Cap'n Proto lists are limited to u32::MAX elements; practical conversation counts are far smaller.
        #[allow(clippy::cast_possible_truncation)]
        let len = index.conversations.len() as u32;
        let mut entries = root.conversations().init(len);
        for (i, entry) in index.conversations.values().enumerate() {
            // SAFETY: Loop index bounded by conversations.len() which fits in u32 (see len above).
            #[allow(clippy::cast_possible_truncation)]
            let idx = i as u32;
            let mut e = entries.at(idx).get();
            e.conversation_record_key()
                .set_str(&entry.conversation_record_key);
            e.contact_username().set_str(&entry.contact_username);
            e.title().set_str(&entry.title);
            e.last_message_preview()
                .set_str(&entry.last_message_preview);
            e.last_message_at().set(entry.last_message_at);
            e.unread_count().set(entry.unread_count);
        }
    })
}

fn unpack_conversation_index(bytes: &[u8]) -> Result<(ConversationIndex, u32)> {
    unpack::<chat_capnp::ConversationIndex, _>(bytes, |root| {
        let entries = root.conversations().get();
        let mut conversations = HashMap::with_capacity(entries.len() as usize);
        for i in 0..entries.len() {
            let e = entries.at(i);
            let entry = ConversationEntry {
                conversation_record_key: e.conversation_record_key().get().as_str()?.to_string(),
                contact_username: e.contact_username().get().as_str()?.to_string(),
                title: e.title().get().as_str()?.to_string(),
                last_message_preview: e.last_message_preview().get().as_str()?.to_string(),
                last_message_at: e.last_message_at(),
                unread_count: e.unread_count(),
            };
            conversations.insert(entry.conversation_record_key.clone(), entry);
        }
        Ok((
            ConversationIndex {
                conversations,
                last_updated: root.last_updated(),
            },
            root.schema_version(),
        ))
    })
}

impl_crdt_model!(
    ConversationIndex,
    id = "conversations",
    display = "ConversationIndex",
    op = OpType::Chat,
    schema = SCHEMA_VERSION,
    feature = "conversations",
    pack = pack_conversation_index,
    unpack = unpack_conversation_index,
);

/// Loads the `ConversationIndex` for the current user, finds the entry matching
/// `conv_key`, applies `f`, saves, enqueues a sync op via the unified mutation
/// API, and bumps the chat-list invalidation token when list-visible data changed.
pub async fn mutate_entry<F>(conv_key: &str, f: F) -> bool
where
    F: FnOnce(&mut ConversationEntry) -> bool,
{
    let Some(ctx) = UserCtx::try_current() else {
        return false;
    };
    match crate::sync::mutate::mutate::<ConversationIndex, bool>(&ctx, |index| {
        let Some(entry) = index.conversations.get_mut(conv_key) else {
            return Ok(MutationResult::unchanged(false));
        };
        if !f(entry) {
            return Ok(MutationResult::unchanged(false));
        }
        index.last_updated = now_epoch_millis();
        Ok(MutationResult::modified(true))
    })
    .await
    {
        Ok(changed) => {
            if changed {
                bump_conversation_list_version();
            }
            changed
        }
        Err(e) => {
            report_nonfatal("chat.conversation", "Failed to mutate ConversationIndex", e);
            false
        }
    }
}

/// Truncates `content` to ~50 chars and updates the conversation preview.
///
/// * **Sent messages** (`page = None`): sets preview + timestamp directly.
/// * **Received pages** (`page = Some`): extracts the last message from the
///   page, skips stale updates, and increments unread count for messages from
///   other users.
pub async fn update_conversation_preview(
    conv_key: &str,
    content: &str,
    timestamp: u64,
    page: Option<&MessagePage>,
) {
    let Some(ctx) = UserCtx::try_current() else {
        return;
    };
    let username = ctx.username.clone();
    let preview: String = content
        .char_indices()
        .take_while(|(i, _)| *i < config::chat::PREVIEW_MAX_CHARS)
        .map(|(_, c)| c)
        .collect();

    mutate_entry(conv_key, |entry| {
        if let Some(pg) = page {
            if timestamp < entry.last_message_at
                || (timestamp == entry.last_message_at && preview == entry.last_message_preview)
            {
                return false;
            }
            let old_last_at = entry.last_message_at;
            entry.last_message_at = timestamp;
            entry.last_message_preview = preview;
            let new_unread: u32 = pg
                .messages
                .iter()
                .filter(|m| m.timestamp > old_last_at && *m.sender_username != *username)
                .count()
                .try_into()
                .unwrap_or(u32::MAX);
            entry.unread_count = entry.unread_count.saturating_add(new_unread);
        } else {
            entry.last_message_at = timestamp;
            entry.last_message_preview = preview;
        }
        true
    })
    .await;
}
