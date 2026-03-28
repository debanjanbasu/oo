//! Conversation and group membership models.

use std::cmp::Reverse;

use crate::{
    helpers::{
        async_utils::now_epoch_millis,
        automerge::from_automerge,
        capnp::{capnp_enum_convert, pack, unpack},
        sync::store_trait::{impl_dht_syncable, merge_by_key, DhtSyncableChild, Mergeable},
    },
    models::{generated::chat_capnp, pending_operation::OpType, sync::FeatureId},
    veilid::{compression::CompressionDomain, sync_manager},
};
use anyhow::Result;
use autosurgeon::{Hydrate, Reconcile};
use veilid_core::{RecordKey, SharedSecret};

/// Subkey within conversation record for metadata.
pub const SUBKEY_CONVERSATION_META: u32 = 0;

/// Expected subkeys for a conversation DHT record.
pub const CONVERSATION_SUBKEY_COUNT: u16 = 4;

/// Current schema version for the `ConversationIndex` Cap'n Proto struct.
const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Reconcile, Hydrate)]
pub enum ConversationType {
    Direct,
    Group,
}

capnp_enum_convert!(ConversationType => chat_capnp::ConversationType {
    Direct,
    Group,
});

/// Metadata for a conversation (stored in subkey 0 of the conversation record).
#[derive(Debug, Clone, PartialEq, Eq, Reconcile, Hydrate)]
pub struct ConversationMeta {
    pub conversation_type: ConversationType,
    pub title: String,
    pub participants: Vec<String>,
    pub created_at: u64,
    pub last_message_at: u64,
    /// Timestamp when the other user started typing (0 = not typing).
    pub typing_at: u64,
    /// Timestamp when the other user last read our messages (0 = never).
    pub read_up_to: u64,
}

impl ConversationMeta {
    pub fn new_direct(other_username: &str) -> Self {
        Self {
            conversation_type: ConversationType::Direct,
            title: other_username.to_string(),
            participants: vec![other_username.to_string()],
            created_at: now_epoch_millis(),
            last_message_at: 0,
            typing_at: 0,
            read_up_to: 0,
        }
    }

    /// Returns true if the other user is currently typing (within last 5 seconds).
    pub fn is_typing(&self) -> bool {
        if self.typing_at == 0 {
            return false;
        }
        let now = now_epoch_millis();
        now.saturating_sub(self.typing_at) < 5000
    }

    /// Mark the other user as typing now.
    pub fn set_typing(&mut self) {
        self.typing_at = now_epoch_millis();
    }

    /// Clear typing indicator.
    pub const fn clear_typing(&mut self) {
        self.typing_at = 0;
    }

    /// Mark messages as read up to a timestamp.
    pub fn mark_read(&mut self, timestamp: u64) {
        self.read_up_to = self.read_up_to.max(timestamp);
    }
}

/// An entry in the conversation index.
#[derive(Debug, Clone, PartialEq, Eq, Reconcile, Hydrate)]
pub struct ConversationEntry {
    pub conversation_record_key: String,
    pub contact_username: String,
    pub conversation_type: ConversationType,
    pub title: String,
    pub last_message_preview: String,
    pub last_message_at: u64,
    pub unread_count: u32,
}

impl ConversationEntry {
    pub fn new(conversation_key: &str, contact: &str, title: &str, conv_type: ConversationType) -> Self {
        Self {
            conversation_record_key: conversation_key.to_string(),
            contact_username: contact.to_string(),
            conversation_type: conv_type,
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
    
    /// Add multiple conversation entries at once, optimized for batch operations
    pub fn add_entries<I>(&mut self, entries: I)
    where
        I: IntoIterator<Item = ConversationEntry>,
    {
        let mut new_entries = Vec::new();
        let mut latest_timestamp = self.last_updated;
        
        for entry in entries {
            // Check for duplicates
            if !self.conversations.iter().any(|e: &ConversationEntry| e.conversation_record_key == entry.conversation_record_key) && 
                !new_entries.iter().any(|e: &ConversationEntry| e.conversation_record_key == entry.conversation_record_key) {
                let entry_ts = entry.last_message_at;
                new_entries.push(entry);
                latest_timestamp = latest_timestamp.max(entry_ts);
            }
        }
        
        if !new_entries.is_empty() {
            self.last_updated = latest_timestamp;
            self.conversations.extend(new_entries);
            // Note: Sorting happens during merge operations, not here
        }
    }
}

impl Mergeable for ConversationIndex {
    fn merge(&mut self, remote: &Self) -> bool {
        let changed = merge_by_key(
            &mut self.conversations,
            &remote.conversations,
            |e| e.conversation_record_key.clone(),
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
    const CHILD_SUBKEYS: u16 = CONVERSATION_SUBKEY_COUNT;
}

// ── DhtSyncable via macro ───────────────────────────────────────────────

impl_dht_syncable!(ConversationIndex {
    table: "oo_chat_conv_idx",
    cols: 1,
    col: 0,
    subkey: 0,
    domain: CompressionDomain::Chat,
    op_type: OpType::Chat,
    schema_version: SCHEMA_VERSION,
    type_name: "ConversationIndex",
    pack: pack_conversation_index,
    unpack: unpack_conversation_index,
});

// ── DHT Sync for ConversationMeta (read-only, no local storage) ─────

impl ConversationMeta {
    pub async fn load_from_dht(
        conversation_key: RecordKey,
        secret: &SharedSecret,
    ) -> Result<Self> {
        let bytes =
            sync_manager::read_subkey(conversation_key, SUBKEY_CONVERSATION_META, secret, CompressionDomain::Chat).await?;
        from_automerge(&bytes)
    }
}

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
            e.conversation_type().set(entry.conversation_type.into());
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
                conversation_type: e.conversation_type()?.into(),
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