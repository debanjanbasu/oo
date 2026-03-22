//! Chat message models and DHT sync utilities.

use std::collections::HashSet;

use crate::{
    helpers::{
        async_utils::now_epoch_millis,
        capnp::{pack, unpack},
        sync::store_trait::{impl_dht_syncable, Mergeable},
    },
    models::{generated::chat_capnp, pending_operation::OpType},
    veilid::compression::CompressionDomain,
};
use anyhow::Result;
use autosurgeon::{Hydrate, Reconcile};

/// Subkey within conversation record for local messages.
pub const SUBKEY_LOCAL_MESSAGES: u32 = 1;

/// Subkey within conversation record for remote messages pointer.
pub const SUBKEY_REMOTE_POINTER: u32 = 2;

/// Expected subkeys for a conversation DHT record.
pub const CONVERSATION_EXPECTED_SUBKEYS: u16 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Reconcile, Hydrate)]
pub enum MessageType {
    Text,
    System,
}

impl From<chat_capnp::MessageType> for MessageType {
    fn from(s: chat_capnp::MessageType) -> Self {
        match s {
            chat_capnp::MessageType::Text => Self::Text,
            chat_capnp::MessageType::System => Self::System,
        }
    }
}

impl From<MessageType> for chat_capnp::MessageType {
    fn from(s: MessageType) -> Self {
        match s {
            MessageType::Text => Self::Text,
            MessageType::System => Self::System,
        }
    }
}

/// A single chat message.
#[derive(Debug, Clone, PartialEq, Eq, Reconcile, Hydrate)]
pub struct ChatMessage {
    pub id: String,
    pub sender_username: String,
    pub content: String,
    pub message_type: MessageType,
    pub timestamp: u64,
    pub delivered: bool,
    /// Timestamp when the message was read by the recipient (0 = not read).
    pub read_at: u64,
}

impl ChatMessage {
    pub fn new_text(sender: &str, content: &str) -> Self {
        let msg = Self {
            id: generate_id(),
            sender_username: sender.to_string(),
            content: content.to_string(),
            message_type: MessageType::Text,
            timestamp: now_epoch_millis(),
            delivered: false,
            read_at: 0,
        };

        // Extract pattern for dictionary training
        let pattern =
            crate::veilid::pattern_extractor::extract_chat_pattern(sender, content, "text");
        if let Err(e) = crate::veilid::sample_collector::collect_chat(pattern) {
            dioxus::logger::tracing::warn!("failed to collect chat pattern: {:?}", e);
        }

        msg
    }
}

/// List of chat messages for a conversation.
#[derive(Debug, Clone, Default, Reconcile, Hydrate)]
pub struct ChatMessageList {
    pub messages: Vec<ChatMessage>,
    pub last_updated: u64,
}

impl ChatMessageList {
    pub fn add_message(&mut self, message: ChatMessage) {
        self.last_updated = message.timestamp;
        self.messages.push(message);
    }
}

impl Mergeable for ChatMessageList {
    fn merge(&mut self, remote: &Self) -> bool {
        if remote.messages.is_empty() {
            return false;
        }
        let mut changed = false;
        let existing_ids: HashSet<String> = self.messages.iter().map(|m| m.id.clone()).collect();
        for msg in &remote.messages {
            if !existing_ids.contains(&msg.id) {
                self.messages.push(msg.clone());
                changed = true;
            }
        }
        if changed {
            self.messages.sort_by_key(|m| m.timestamp);
            self.last_updated = self.messages.last().map_or(0, |m| m.timestamp);
        }
        changed
    }
}

// ── DhtSyncable via macro ───────────────────────────────────────────────

impl_dht_syncable!(ChatMessageList {
    table: "oo_chat_msgs",
    cols: 1,
    col: 0,
    subkey: SUBKEY_LOCAL_MESSAGES,
    domain: CompressionDomain::Chat,
    op_type: OpType::Chat,
    pack: pack_message_list,
    unpack: unpack_message_list,
});

// ── ID generation ────────────────────────────────────────────────────────

fn generate_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let ts = now_epoch_millis();
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{ts:016x}{seq:016x}")
}

// ── Cap'n Proto helpers ──────────────────────────────────────────────────

fn pack_message_list(list: &ChatMessageList) -> Result<Vec<u8>> {
    pack::<chat_capnp::ChatMessageList>(|mut root| {
        root.last_updated().set(list.last_updated);
        #[allow(clippy::cast_possible_truncation)]
        let len = list.messages.len() as u32;
        let mut msgs = root.messages().init(len);
        for (i, msg) in list.messages.iter().enumerate() {
            #[allow(clippy::cast_possible_truncation)]
            let idx = i as u32;
            let mut entry = msgs.at(idx).get();
            entry.id().set_str(&msg.id);
            entry.sender_username().set_str(&msg.sender_username);
            entry.content().set_str(&msg.content);
            entry.message_type().set(msg.message_type.into());
            entry.timestamp().set(msg.timestamp);
            entry.delivered().set(msg.delivered);
        }
    })
}

fn unpack_message_list(bytes: &[u8]) -> Result<ChatMessageList> {
    unpack::<chat_capnp::ChatMessageList, _>(bytes, |root| {
        let msgs = root.messages().get();
        let mut messages = Vec::with_capacity(msgs.len() as usize);
        for i in 0..msgs.len() {
            let msg = msgs.at(i);
            messages.push(ChatMessage {
                id: msg.id().get().as_str()?.to_string(),
                sender_username: msg.sender_username().get().as_str()?.to_string(),
                content: msg.content().get().as_str()?.to_string(),
                message_type: msg.message_type()?.into(),
                timestamp: msg.timestamp(),
                delivered: msg.delivered(),
                read_at: 0, // Not stored in Cap'n Proto, will be set by recipient
            });
        }
        Ok(ChatMessageList {
            messages,
            last_updated: root.last_updated(),
        })
    })
}
