//! Conversation and group membership models.

use std::cmp::Reverse;

use dioxus::logger::tracing::warn;

use crate::{
    helpers::{
        async_utils::now_epoch_millis,
        capnp::{pack, unpack},
        sync::store_trait::{impl_dht_syncable, merge_by_key, DhtSyncable, DhtSyncableChild, Mergeable},
    },
    models::{generated::chat_capnp, pending_operation::OpType},
    identity::models::FeatureId,
    compression::codec::CompressionDomain,
};
use anyhow::Result;
use autosurgeon::{Hydrate, Reconcile};

/// Expected subkeys for the conversation index child DHT record.
const CONVERSATION_INDEX_SUBKEYS: u16 = 1;

/// Current schema version for the `ConversationIndex` Cap'n Proto struct.
const SCHEMA_VERSION: u32 = 1;

/// Lightweight snapshot of conversation metadata for the `CONVERSATION_META`
/// global signal. Replaces anonymous `(u64, u64, u64)` tuples with named fields.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ConversationMetaSnapshot {
    /// Timestamp when the remote user started typing (0 = not typing).
    pub typing_at: u64,
    /// Timestamp up to which the remote user has read our messages.
    pub read_up_to: u64,
    /// Timestamp when `read_up_to` was last updated by the remote user.
    pub read_at: u64,
    /// Bumped when new messages are merged from a remote feed, so the
    /// hooks `meta_version` memo triggers a UI refresh.
    pub last_feed_update: u64,
    /// Number of peers currently typing. `StopTyping` only clears
    /// `typing_at` when this drops to zero, preventing one peer's stop
    /// from cancelling another peer's indicator in group chat.
    pub typers_count: u32,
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
    pub conversations: Vec<ConversationEntry>,
    pub last_updated: u64,
}

impl ConversationIndex {
    pub fn add_entry(&mut self, entry: ConversationEntry) {
        if self.conversations.iter().any(|e| e.conversation_record_key == entry.conversation_record_key) {
            return;
        }
        self.last_updated = now_epoch_millis();
        self.conversations.push(entry);
    }
}

/// Loads the `ConversationIndex` for `username`, finds the entry matching
/// `conv_key`, applies `f`, re-sorts by `last_message_at` descending, and saves.
/// The lock→load→find→mutate→sort→save boilerplate is centralised here.
pub async fn mutate_entry<F>(username: &str, conv_key: &str, f: F)
where
    F: FnOnce(&mut ConversationEntry) -> bool,
{
    let _guard = crate::helpers::store_lock::lock_store(username.as_bytes()).await;
    let Ok(mut conv_index) = ConversationIndex::load_local(username.as_bytes()).await else {
        return;
    };
    let Some(entry) = conv_index
        .conversations
        .iter_mut()
        .find(|c| c.conversation_record_key == conv_key)
    else {
        return;
    };
    if !f(entry) {
        return;
    }
    conv_index.last_updated = now_epoch_millis();
    conv_index
        .conversations
        .sort_by_key(|c| Reverse(c.last_message_at));
    if let Err(e) = conv_index.save_local(username.as_bytes()).await {
        warn!("Failed to save ConversationIndex: {e}");
    }
}

impl Mergeable for ConversationIndex {
    fn merge(&mut self, remote: &Self) -> bool {
        let changed = merge_by_key(
            &mut self.conversations,
            &remote.conversations,
            |e| e.conversation_record_key.as_str(),
            |e| e.last_message_at,
            |conversations| conversations.sort_by_key(|b| Reverse(b.last_message_at)),
        );
        if changed {
            self.last_updated = self.last_updated.max(remote.last_updated);
        }
        changed
    }
}

impl DhtSyncableChild for ConversationIndex {
    const FEATURE_ID: FeatureId = FeatureId::Conversations;
    const CHILD_SUBKEYS: u16 = CONVERSATION_INDEX_SUBKEYS;
}

// ── DhtSyncable via macro ───────────────────────────────────────────────

impl_dht_syncable!(ConversationIndex {
    table: "oo_chat_conv_idx",
    cols: 1,
    col: 0,
    subkey: 0,
    domain: CompressionDomain::Structured,
    op_type: OpType::Chat,
    schema_version: SCHEMA_VERSION,
    type_name: "ConversationIndex",
    pack: pack_conversation_index,
    unpack: unpack_conversation_index,
});

// ── Cap'n Proto helpers ────────────────────────────────────────────────

fn pack_conversation_index(index: &ConversationIndex) -> Result<Vec<u8>> {
    pack::<chat_capnp::ConversationIndex>(|mut root| {
        root.schema_version().set(SCHEMA_VERSION);
        root.last_updated().set(index.last_updated);
        #[allow(clippy::cast_possible_truncation)]
        let len = index.conversations.len() as u32;
        let mut entries = root.conversations().init(len);
        for (i, entry) in index.conversations.iter().enumerate() {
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
        let mut conversations = Vec::with_capacity(entries.len() as usize);
        for i in 0..entries.len() {
            let e = entries.at(i);
            conversations.push(ConversationEntry {
                conversation_record_key: e.conversation_record_key().get().as_str()?.to_string(),
                contact_username: e.contact_username().get().as_str()?.to_string(),
                title: e.title().get().as_str()?.to_string(),
                last_message_preview: e.last_message_preview().get().as_str()?.to_string(),
                last_message_at: e.last_message_at(),
                unread_count: e.unread_count(),
            });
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
