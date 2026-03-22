//! Conversation and group membership models.

use std::cmp::Reverse;

use crate::{
    helpers::{
        async_utils::now_epoch_millis,
        automerge::from_automerge,
        capnp::{pack, unpack},
        sync::store_trait::{impl_dht_syncable, DhtSyncableChild, Mergeable},
    },
    models::{generated::chat_capnp, pending_operation::OpType, sync::SyncPointers},
    veilid::{compression::CompressionDomain, sync_manager},
};
use anyhow::Result;
use autosurgeon::{Hydrate, Reconcile};
use veilid_core::{RecordKey, SharedSecret};

/// Subkey within conversation record for metadata.
pub const SUBKEY_CONVERSATION_META: u32 = 0;

/// Expected subkeys for a conversation DHT record.
pub const CONVERSATION_SUBKEY_COUNT: u16 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Reconcile, Hydrate)]
pub enum ConversationType {
    Direct,
    Group,
}

impl From<chat_capnp::ConversationType> for ConversationType {
    fn from(s: chat_capnp::ConversationType) -> Self {
        match s {
            chat_capnp::ConversationType::Direct => Self::Direct,
            chat_capnp::ConversationType::Group => Self::Group,
        }
    }
}

impl From<ConversationType> for chat_capnp::ConversationType {
    fn from(s: ConversationType) -> Self {
        match s {
            ConversationType::Direct => Self::Direct,
            ConversationType::Group => Self::Group,
        }
    }
}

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
        self.last_updated = now_epoch_millis();
        self.conversations.push(entry);
    }
}

impl Mergeable for ConversationIndex {
    fn merge(&mut self, remote: &Self) -> bool {
        if remote.conversations.is_empty() {
            return false;
        }
        let mut changed = false;
        for remote_entry in &remote.conversations {
            if let Some(existing) = self
                .conversations
                .iter_mut()
                .find(|e| e.conversation_record_key == remote_entry.conversation_record_key)
            {
                if remote_entry.last_message_at > existing.last_message_at {
                    *existing = remote_entry.clone();
                    changed = true;
                }
            } else {
                self.conversations.push(remote_entry.clone());
                changed = true;
            }
        }
        if changed {
            self.conversations.sort_by_key(|b| Reverse(b.last_message_at));
            self.last_updated = now_epoch_millis();
        }
        changed
    }
}

impl DhtSyncableChild for ConversationIndex {
    const FEATURE_ID: &'static str = "conversations";
    const CHILD_SUBKEYS: u16 = CONVERSATION_SUBKEY_COUNT;

    fn child_pointer(pointers: &SyncPointers) -> Option<&crate::models::sync::ChildPointer> {
        pointers.conversations.as_ref()
    }

    fn set_child_pointer(pointers: &mut SyncPointers, cp: crate::models::sync::ChildPointer) {
        pointers.conversations = Some(cp);
    }
}

// ── DhtSyncable via macro ───────────────────────────────────────────────

impl_dht_syncable!(ConversationIndex {
    table: "oo_chat_conv_idx",
    cols: 1,
    col: 0,
    subkey: 0,
    domain: CompressionDomain::Chat,
    op_type: OpType::Chat,
    pack: pack_conversation_index,
    unpack: unpack_conversation_index,
});

// ── DHT Sync for ConversationMeta (read-only, no local storage) ─────────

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

// ── Cap'n Proto helpers ──────────────────────────────────────────────────

fn pack_conversation_index(index: &ConversationIndex) -> Result<Vec<u8>> {
    pack::<chat_capnp::ConversationIndex>(|mut root| {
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

fn unpack_conversation_index(bytes: &[u8]) -> Result<ConversationIndex> {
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
        Ok(ConversationIndex {
            conversations,
            last_updated: root.last_updated(),
        })
    })
}
