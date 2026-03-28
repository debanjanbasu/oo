//! Chat message models, storage, and sync utilities.

use crate::{
    helpers::{
        async_utils::now_epoch_millis,
        capnp::{capnp_enum_convert, pack, unpack},
        sync::store_trait::{impl_dht_syncable, merge_by_key, DhtSyncable, Mergeable},
    },
    models::{generated::chat_capnp, pending_operation::OpType},
    veilid::compression::CompressionDomain,
};
use anyhow::Result;
use autosurgeon::{Hydrate, Reconcile};
use std::{fmt, sync::atomic::{AtomicU64, Ordering}};
use veilid_core::{KeyPair, RecordKey, SharedSecret};

/// Subkey index for local messages in conversation record.
pub const SUBKEY_LOCAL_MESSAGES: u32 = 1;

/// Subkey index for the pointer to the remote record in a conversation.
pub const SUBKEY_REMOTE_POINTER: u32 = 2;

/// Expected subkey count for direct conversation records.
pub const CONVERSATION_EXPECTED_SUBKEYS: u16 = 4;

/// Current schema version for the `ChatMessageList` Cap'n Proto struct.
const SCHEMA_VERSION: u32 = 1;

/// Message type discriminator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Reconcile, Hydrate)]
pub enum MessageType {
    Text,
    System,
}

capnp_enum_convert!(MessageType => chat_capnp::MessageType {
    Text,
    System,
});

impl fmt::Display for MessageType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Text => "text",
            Self::System => "system",
        })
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
        Self {
            id: generate_id(),
            sender_username: sender.to_string(),
            content: content.to_string(),
            message_type: MessageType::Text,
            timestamp: now_epoch_millis(),
            delivered: false,
            read_at: 0,
        }
    }
}

/// List of chat messages for a conversation.
#[derive(Debug, Clone, Default, Reconcile, Hydrate)]
pub struct ChatMessageList {
    pub messages: Vec<ChatMessage>,
    pub last_updated: u64,
}

impl ChatMessageList {
    pub fn add_message(&mut self, msg: ChatMessage) {
        if !self.messages.iter().any(|m| m.id == msg.id) {
            self.last_updated = msg.timestamp;
            self.messages.push(msg);
            self.messages.sort_by_key(|m| m.timestamp);
        }
    }
    
    /// Add multiple messages at once, optimized for batch operations
    pub fn add_messages<I>(&mut self, messages: I)
    where
        I: IntoIterator<Item = ChatMessage>,
    {
        let mut new_messages = Vec::new();
        let mut latest_timestamp = self.last_updated;
        
        for msg in messages {
            // Check for duplicates
            if !self.messages.iter().any(|m: &ChatMessage| m.id == msg.id) && 
               !new_messages.iter().any(|m: &ChatMessage| m.id == msg.id) {
                latest_timestamp = latest_timestamp.max(msg.timestamp);
                new_messages.push(msg);
            }
        }
        
        if !new_messages.is_empty() {
            self.last_updated = latest_timestamp;
            self.messages.extend(new_messages);
            self.messages.sort_by_key(|m| m.timestamp);
        }
    }

    /// Creates a new text message, collects a chat sample, and adds it to the list.
    fn prepare_text_message(&mut self, sender: &str, content: &str) -> ChatMessage {
        collect_chat_sample(sender, content);
        let msg = ChatMessage::new_text(sender, content);
        self.add_message(msg.clone());
        msg
    }

    /// Appends a new text message and persists locally.
    pub async fn send_text_message(
        &mut self,
        conversation_key: &[u8],
        sender: &str,
        content: &str,
    ) -> Result<ChatMessage> {
        let msg = self.prepare_text_message(sender, content);
        self.save_local(conversation_key).await?;
        Ok(msg)
    }

    /// Appends a new text message and attempts immediate DHT sync with local fallback.
    pub async fn send_and_sync_text(
        &mut self,
        conversation_key: &[u8],
        sender: &str,
        content: &str,
        conv_dht_key: RecordKey,
        keypair: KeyPair,
        secret: &SharedSecret,
    ) -> Result<ChatMessage> {
        let msg = self.prepare_text_message(sender, content);
        self.save_local_then_sync(conversation_key, sender, conv_dht_key, keypair, secret).await?;
        Ok(msg)
    }
}

impl Mergeable for ChatMessageList {
    fn merge(&mut self, remote: &Self) -> bool {
        let changed = merge_by_key(
            &mut self.messages,
            &remote.messages,
            |m| m.id.clone(),
            |m| m.timestamp,
            |messages| messages.sort_by_key(|m| m.timestamp),
        );
        if changed {
            self.last_updated = self.last_updated.max(remote.last_updated);
        }
        changed
    }
}

// ── DhtSyncable via macro ───────────────────────────────────────────────

impl_dht_syncable!(ChatMessageList {
    table: "oo_chat_messages",
    cols: 1,
    col: 0,
    subkey: 1, // Subkey 1 for messages in conversation record
    domain: CompressionDomain::Chat,
    op_type: OpType::Chat,
    schema_version: SCHEMA_VERSION,
    type_name: "ChatMessageList",
    pack: pack_message_list,
    unpack: unpack_message_list,
});

// ── Sample collection ──────────────────────────────────────────────────

fn collect_chat_sample(sender: &str, content: &str) {
    let pattern = crate::veilid::pattern_extractor::extract_chat_pattern(sender, content, MessageType::Text);
    if let Err(e) = crate::veilid::sample_collector::collect_chat(pattern) {
        dioxus::logger::tracing::debug!("failed to collect chat pattern: {:?}", e);
    }
}

// ── ID generation ────────────────────────────────────────────────────

static INSTANCE_COUNTER: AtomicU64 = AtomicU64::new(0);

fn generate_id() -> String {
    let ts = now_epoch_millis();
    let instance = INSTANCE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    format!("{ts:016x}{pid:08x}{instance:08x}")
}

// ── Cap'n Proto helpers ────────────────────────────────────────────────

fn pack_message_list(list: &ChatMessageList) -> Result<Vec<u8>> {
    pack::<chat_capnp::ChatMessageList>(|mut root| {
        root.schema_version().set(SCHEMA_VERSION);
        root.last_updated().set(list.last_updated);
        #[allow(clippy::cast_possible_truncation)]
        let len = list.messages.len() as u32;
        let mut messages = root.messages().init(len);
        for (i, msg) in list.messages.iter().enumerate() {
            #[allow(clippy::cast_possible_truncation)]
            let idx = i as u32;
            let mut entry = messages.at(idx).get();
            entry.id().set_str(&msg.id);
            entry.sender_username().set_str(&msg.sender_username);
            entry.content().set_str(&msg.content);
            entry.message_type().set(msg.message_type.into());
            entry.timestamp().set(msg.timestamp);
            entry.delivered().set(msg.delivered);
            entry.read_at().set(msg.read_at);
        }
    })
}

fn unpack_message_list(bytes: &[u8]) -> Result<(ChatMessageList, u32)> {
    unpack::<chat_capnp::ChatMessageList, _>(bytes, |root| {
        let list = root.messages().get();
        let mut messages = Vec::with_capacity(list.len() as usize);
        for i in 0..list.len() {
            let msg = list.at(i);
            messages.push(ChatMessage {
                id: msg.id().get().as_str()?.to_string(),
                sender_username: msg.sender_username().get().as_str()?.to_string(),
                content: msg.content().get().as_str()?.to_string(),
                message_type: msg.message_type()?.into(),
                timestamp: msg.timestamp(),
                delivered: msg.delivered(),
                read_at: msg.read_at(),
            });
        }
        Ok((
            ChatMessageList {
                messages,
                last_updated: root.last_updated(),
            },
            root.schema_version(),
        ))
    })
}