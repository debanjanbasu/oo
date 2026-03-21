//! Conversation and group membership models.

use crate::{
    helpers::{
        async_utils::now_epoch_millis,
        automerge::{from_automerge, reconcile_to_automerge},
        capnp::{pack, unpack},
    },
    models::generated::chat_capnp,
    veilid::{sync_manager, table_store},
};
use anyhow::Result;
use autosurgeon::{Hydrate, Reconcile};
use veilid_core::{KeyPair, RecordKey, SharedSecret};

/// Subkey within conversation record for metadata.
pub const SUBKEY_CONVERSATION_META: u32 = 0;

/// Subkey within conversation record for group membership.
pub const SUBKEY_GROUP_MEMBERSHIP: u32 = 3;

/// Expected subkeys for a conversation DHT record.
pub const CONVERSATION_SUBKEY_COUNT: u16 = 4;

/// Conversation type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConversationKind {
    Direct,
    Group,
}

impl ConversationKind {
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::Group => "group",
        }
    }
}

/// Metadata for a conversation (stored in subkey 0 of the conversation record).
#[derive(Debug, Clone, PartialEq, Eq, Reconcile, Hydrate)]
pub struct ConversationMeta {
    pub conversation_type: String,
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
            conversation_type: ConversationKind::Direct.as_str().to_string(),
            title: other_username.to_string(),
            participants: vec![other_username.to_string()],
            created_at: now_epoch_millis(),
            last_message_at: 0,
            typing_at: 0,
            read_up_to: 0,
        }
    }

    pub fn new_group(title: &str, creator: &str) -> Self {
        Self {
            conversation_type: ConversationKind::Group.as_str().to_string(),
            title: title.to_string(),
            participants: vec![creator.to_string()],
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

/// A member in a group chat.
#[derive(Debug, Clone, PartialEq, Eq, Reconcile, Hydrate)]
pub struct GroupMember {
    pub username: String,
    pub dht_key: String,
    pub role: String,
}

/// Group membership data (stored in subkey 3 of conversation record).
#[derive(Debug, Clone, Default, PartialEq, Eq, Reconcile, Hydrate)]
pub struct GroupMembership {
    pub title: String,
    pub members: Vec<GroupMember>,
    pub created_by: String,
    pub created_at: u64,
}

impl GroupMembership {
    pub fn new(title: &str, creator: &str) -> Self {
        Self {
            title: title.to_string(),
            members: Vec::new(),
            created_by: creator.to_string(),
            created_at: now_epoch_millis(),
        }
    }

    pub fn add_member(&mut self, username: &str, dht_key: &str, role: &str) {
        if !self.members.iter().any(|m| m.username == username) {
            self.members.push(GroupMember {
                username: username.to_string(),
                dht_key: dht_key.to_string(),
                role: role.to_string(),
            });
        }
    }

    pub fn remove_member(&mut self, username: &str) {
        self.members.retain(|m| m.username != username);
    }
}

/// An entry in the conversation index.
#[derive(Debug, Clone, PartialEq, Eq, Reconcile, Hydrate)]
pub struct ConversationEntry {
    pub conversation_record_key: String,
    pub contact_username: String,
    pub conversation_type: String,
    pub title: String,
    pub last_message_preview: String,
    pub last_message_at: u64,
    pub unread_count: u32,
}

impl ConversationEntry {
    pub fn new(conversation_key: &str, contact: &str, title: &str, conv_type: &str) -> Self {
        Self {
            conversation_record_key: conversation_key.to_string(),
            contact_username: contact.to_string(),
            conversation_type: conv_type.to_string(),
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

    pub fn remove_entry(&mut self, conversation_key: &str) -> bool {
        let initial_len = self.conversations.len();
        self.conversations
            .retain(|e| e.conversation_record_key != conversation_key);
        let removed = self.conversations.len() < initial_len;
        if removed {
            self.last_updated = now_epoch_millis();
        }
        removed
    }

    pub fn find_by_key(&self, key: &str) -> Option<&ConversationEntry> {
        self.conversations
            .iter()
            .find(|e| e.conversation_record_key == key)
    }

    pub fn find_by_contact(&self, username: &str) -> Option<&ConversationEntry> {
        self.conversations
            .iter()
            .find(|e| e.contact_username == username)
    }

    pub fn merge(&mut self, remote: &Self) -> bool {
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
            self.conversations.sort_by(|a, b| b.last_message_at.cmp(&a.last_message_at));
            self.last_updated = now_epoch_millis();
        }
        changed
    }
}

// ── Local storage ────────────────────────────────────────────────────────

const CONVERSATION_INDEX_TABLE: &str = "oo_chat_conv_idx";
const CONVERSATION_INDEX_TABLE_COLS: u32 = 1;
const CONVERSATION_INDEX_COL: u32 = 0;

impl ConversationIndex {
    pub async fn load(username: &str) -> Result<Self> {
        let Some(bytes) = table_store::load_opt(
            CONVERSATION_INDEX_TABLE,
            CONVERSATION_INDEX_TABLE_COLS,
            CONVERSATION_INDEX_COL,
            username.as_bytes(),
        )
        .await?
        else {
            return Ok(Self::default());
        };
        unpack_conversation_index(&bytes)
    }

    pub async fn save(&self, username: &str) -> Result<()> {
        let buf = pack_conversation_index(self)?;
        table_store::store(
            CONVERSATION_INDEX_TABLE,
            CONVERSATION_INDEX_TABLE_COLS,
            CONVERSATION_INDEX_COL,
            username.as_bytes(),
            &buf,
        )
        .await
    }
}

// ── DHT Sync ────────────────────────────────────────────────────────────

impl ConversationIndex {
    pub async fn sync_to_dht(
        &self,
        conv_index_key: RecordKey,
        keypair: KeyPair,
        secret: &SharedSecret,
    ) -> Result<()> {
        let existing = sync_manager::read_subkey(conv_index_key.clone(), 0, secret)
            .await
            .ok();
        let bytes = reconcile_to_automerge(existing.as_deref(), self)?;
        sync_manager::write_subkey(conv_index_key, Some(keypair), 0, &bytes, secret).await
    }

    pub async fn load_from_dht(conv_index_key: RecordKey, secret: &SharedSecret) -> Result<Self> {
        let bytes = sync_manager::read_subkey(conv_index_key, 0, secret).await?;
        from_automerge(&bytes)
    }
}

// ── DHT Sync for ConversationMeta ───────────────────────────────────────

impl ConversationMeta {
    pub async fn sync_to_dht(
        &self,
        conversation_key: RecordKey,
        keypair: KeyPair,
        secret: &SharedSecret,
    ) -> Result<()> {
        let existing =
            sync_manager::read_subkey(conversation_key.clone(), SUBKEY_CONVERSATION_META, secret)
                .await
                .ok();
        let bytes = reconcile_to_automerge(existing.as_deref(), self)?;
        sync_manager::write_subkey(
            conversation_key,
            Some(keypair),
            SUBKEY_CONVERSATION_META,
            &bytes,
            secret,
        )
        .await
    }

    pub async fn load_from_dht(
        conversation_key: RecordKey,
        secret: &SharedSecret,
    ) -> Result<Self> {
        let bytes =
            sync_manager::read_subkey(conversation_key, SUBKEY_CONVERSATION_META, secret).await?;
        from_automerge(&bytes)
    }
}

// ── DHT Sync for GroupMembership ────────────────────────────────────────

impl GroupMembership {
    pub async fn sync_to_dht(
        &self,
        conversation_key: RecordKey,
        keypair: KeyPair,
        secret: &SharedSecret,
    ) -> Result<()> {
        let existing =
            sync_manager::read_subkey(conversation_key.clone(), SUBKEY_GROUP_MEMBERSHIP, secret)
                .await
                .ok();
        let bytes = reconcile_to_automerge(existing.as_deref(), self)?;
        sync_manager::write_subkey(
            conversation_key,
            Some(keypair),
            SUBKEY_GROUP_MEMBERSHIP,
            &bytes,
            secret,
        )
        .await
    }

    pub async fn load_from_dht(
        conversation_key: RecordKey,
        secret: &SharedSecret,
    ) -> Result<Self> {
        let bytes =
            sync_manager::read_subkey(conversation_key, SUBKEY_GROUP_MEMBERSHIP, secret).await?;
        from_automerge(&bytes)
    }
}

// ── Cap'n Proto helpers ──────────────────────────────────────────────────

pub fn pack_conversation_index(index: &ConversationIndex) -> Result<Vec<u8>> {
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
            e.conversation_type().set(if entry.conversation_type == "group" {
                chat_capnp::ConversationType::Group
            } else {
                chat_capnp::ConversationType::Direct
            });
            e.title().set_str(&entry.title);
            e.last_message_preview()
                .set_str(&entry.last_message_preview);
            e.last_message_at().set(entry.last_message_at);
            e.unread_count().set(entry.unread_count);
        }
    })
}

pub fn unpack_conversation_index(bytes: &[u8]) -> Result<ConversationIndex> {
    unpack::<chat_capnp::ConversationIndex, _>(bytes, |root| {
        let entries = root.conversations().get();
        let mut conversations = Vec::with_capacity(entries.len() as usize);
        for i in 0..entries.len() {
            let e = entries.at(i);
            conversations.push(ConversationEntry {
                conversation_record_key: e.conversation_record_key().get().as_str()?.to_string(),
                contact_username: e.contact_username().get().as_str()?.to_string(),
conversation_type: match e.conversation_type()? {
	chat_capnp::ConversationType::Group => "group".to_string(),
	_ => "direct".to_string(),
},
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
