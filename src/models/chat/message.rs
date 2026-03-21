//! Chat message models and DHT sync utilities.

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

/// Subkey within conversation record for local messages.
pub const SUBKEY_LOCAL_MESSAGES: u32 = 1;

/// Subkey within conversation record for remote messages pointer.
pub const SUBKEY_REMOTE_POINTER: u32 = 2;

/// Expected subkeys for a conversation DHT record.
pub const CONVERSATION_EXPECTED_SUBKEYS: u16 = 4;

/// A single chat message.
#[derive(Debug, Clone, PartialEq, Eq, Reconcile, Hydrate)]
pub struct ChatMessage {
    pub id: String,
    pub sender_username: String,
    pub content: String,
    pub message_type: String,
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
            message_type: "text".to_string(),
            timestamp: now_epoch_millis(),
            delivered: false,
            read_at: 0,
        };

        // Extract pattern for dictionary training
        let pattern = crate::veilid::pattern_extractor::extract_chat_pattern(
            sender,
            content,
            "text",
        );
        if let Err(e) = crate::veilid::sample_collector::collect_chat(pattern) {
            dioxus::logger::tracing::warn!("failed to collect chat pattern: {:?}", e);
        }

        msg
    }

    pub fn new_system(content: &str) -> Self {
        Self {
            id: generate_id(),
            sender_username: "system".to_string(),
            content: content.to_string(),
            message_type: "system".to_string(),
            timestamp: now_epoch_millis(),
            delivered: true,
            read_at: now_epoch_millis(),
        }
    }

    /// Mark message as read now.
    pub fn mark_read(&mut self) {
        self.read_at = now_epoch_millis();
    }

    /// Returns true if this message has been read.
    pub const fn is_read(&self) -> bool {
        self.read_at > 0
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

    pub fn merge(&mut self, remote: &Self) -> bool {
        if remote.messages.is_empty() {
            return false;
        }
        let mut changed = false;
        let existing_ids: std::collections::HashSet<String> =
            self.messages.iter().map(|m| m.id.clone()).collect();
        for msg in &remote.messages {
            if !existing_ids.contains(&msg.id) {
                self.messages.push(msg.clone());
                changed = true;
            }
        }
        if changed {
            self.messages.sort_by_key(|m| m.timestamp);
            self.last_updated = self
                .messages
                .last()
                .map_or(0, |m| m.timestamp);
        }
        changed
    }
}

// ── Local storage (Table Store) ────────────────────────────────────────────

const CHAT_MESSAGES_TABLE: &str = "oo_chat_msgs";
const CHAT_MESSAGES_TABLE_COLS: u32 = 1;
const CHAT_MESSAGES_COL: u32 = 0;

impl ChatMessageList {
    pub async fn load_local(conversation_key: &str) -> Result<Self> {
        let Some(bytes) = table_store::load_opt(
            CHAT_MESSAGES_TABLE,
            CHAT_MESSAGES_TABLE_COLS,
            CHAT_MESSAGES_COL,
            conversation_key.as_bytes(),
        )
        .await?
        else {
            return Ok(Self::default());
        };
        unpack_message_list(&bytes)
    }

    pub async fn save_local(&self, conversation_key: &str) -> Result<()> {
        let buf = pack_message_list(self)?;
        table_store::store(
            CHAT_MESSAGES_TABLE,
            CHAT_MESSAGES_TABLE_COLS,
            CHAT_MESSAGES_COL,
            conversation_key.as_bytes(),
            &buf,
        )
        .await
    }
}

// ── DHT Sync (CRDT-based) ───────────────────────────────────────────────

impl ChatMessageList {
    pub async fn sync_to_dht(
        &self,
        conversation_key: RecordKey,
        keypair: KeyPair,
        secret: &SharedSecret,
    ) -> Result<()> {
        let existing =
            sync_manager::read_subkey(conversation_key.clone(), SUBKEY_LOCAL_MESSAGES, secret)
                .await
                .ok();
        let bytes = reconcile_to_automerge(existing.as_deref(), self)?;
        sync_manager::write_subkey(
            conversation_key,
            Some(keypair),
            SUBKEY_LOCAL_MESSAGES,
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
            sync_manager::read_subkey(conversation_key, SUBKEY_LOCAL_MESSAGES, secret).await?;
        from_automerge(&bytes)
    }
}

// ── ID generation ────────────────────────────────────────────────────────

fn generate_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let ts = now_epoch_millis();
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{ts:016x}{seq:016x}")
}

// ── Cap'n Proto helpers ──────────────────────────────────────────────────

pub fn pack_message_list(list: &ChatMessageList) -> Result<Vec<u8>> {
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
            entry.message_type().set(if msg.message_type == "system" {
                chat_capnp::MessageType::System
            } else {
                chat_capnp::MessageType::Text
            });
            entry.timestamp().set(msg.timestamp);
            entry.delivered().set(msg.delivered);
        }
    })
}

pub fn unpack_message_list(bytes: &[u8]) -> Result<ChatMessageList> {
    unpack::<chat_capnp::ChatMessageList, _>(bytes, |root| {
        let msgs = root.messages().get();
        let mut messages = Vec::with_capacity(msgs.len() as usize);
        for i in 0..msgs.len() {
            let msg = msgs.at(i);
        messages.push(ChatMessage {
            id: msg.id().get().as_str()?.to_string(),
            sender_username: msg.sender_username().get().as_str()?.to_string(),
            content: msg.content().get().as_str()?.to_string(),
message_type: match msg.message_type()? {
	chat_capnp::MessageType::System => "system".to_string(),
	_ => "text".to_string(),
},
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
