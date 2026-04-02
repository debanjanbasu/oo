//! Chat message models, storage, and sync utilities.

use crate::{
    helpers::{
        async_utils::now_epoch_millis,
        capnp::{pack, unpack},
        sync::store_trait::{impl_dht_syncable, merge_by_key, DhtSyncable, Mergeable},
    },
    models::{generated::chat_capnp, pending_operation::OpType},
    veilid::compression::CompressionDomain,
};
use anyhow::Result;
use autosurgeon::{Hydrate, Reconcile};
use std::sync::{OnceLock, atomic::{AtomicU64, Ordering}};
use veilid_core::{KeyPair, RecordKey, SharedSecret};

/// Subkey index for local messages in conversation record.
pub const SUBKEY_LOCAL_MESSAGES: u32 = 1;

/// Subkey index for the pointer to the remote record in a conversation.
pub const SUBKEY_REMOTE_POINTER: u32 = 2;

/// Expected subkey count for direct conversation records.
pub const CONVERSATION_EXPECTED_SUBKEYS: u16 = 4;

/// Current schema version for the `ChatMessageList` Cap'n Proto struct.
const SCHEMA_VERSION: u32 = 1;

/// Message delivery state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Reconcile, Hydrate)]
pub enum DeliveryState {
    #[default]
    Pending,
    Delivered,
    Read { at: u64 },
}

impl DeliveryState {
    pub const fn is_delivered(&self) -> bool {
        !matches!(self, Self::Pending)
    }

    pub const fn read_at(&self) -> Option<u64> {
        match self {
            Self::Read { at } => Some(*at),
            _ => None,
        }
    }
}

impl From<DeliveryState> for chat_capnp::DeliveryState {
    fn from(state: DeliveryState) -> Self {
        match state {
            DeliveryState::Pending => Self::Pending,
            DeliveryState::Delivered => Self::Delivered,
            DeliveryState::Read { .. } => Self::Read,
        }
    }
}



/// A single chat message.
#[derive(Debug, Clone, PartialEq, Eq, Reconcile, Hydrate)]
pub struct ChatMessage {
    pub id: String,
    pub sender_username: String,
    pub content: String,
    pub timestamp: u64,
    pub delivery: DeliveryState,
}

impl ChatMessage {
    pub fn new_text(sender: &str, content: &str) -> Self {
        Self {
            id: generate_id(),
            sender_username: sender.to_string(),
            content: content.to_string(),
            timestamp: now_epoch_millis(),
            delivery: DeliveryState::Pending,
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
        let start = self.messages.partition_point(|m| m.timestamp < msg.timestamp);
        let end = self.messages.partition_point(|m| m.timestamp <= msg.timestamp);
        if self.messages[start..end].iter().any(|m| m.id == msg.id) {
            return;
        }
        self.last_updated = self.last_updated.max(msg.timestamp);
        self.messages.insert(end, msg);
    }

    /// Marks outgoing messages as read up to `read_up_to` timestamp.
    /// Returns `true` if any delivery states were updated.
    pub fn apply_read_up_to(&mut self, username: &str, read_up_to: u64, read_at: u64) -> bool {
        if read_up_to == 0 {
            return false;
        }

        let mut changed = false;
        for msg in &mut self.messages {
            if msg.sender_username != username || msg.timestamp > read_up_to {
                continue;
            }

            msg.delivery = match msg.delivery {
                DeliveryState::Read { at } if at >= read_at.max(read_up_to) => DeliveryState::Read { at },
                _ => {
                    changed = true;
                    DeliveryState::Read { at: read_at.max(read_up_to) }
                }
            };
        }

        changed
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

fn message_merge_version(msg: &ChatMessage) -> u64 {
    let rank = match msg.delivery {
        DeliveryState::Pending => 0,
        DeliveryState::Delivered => 1,
        DeliveryState::Read { .. } => 2,
    };
    msg.delivery
        .read_at()
        .unwrap_or(msg.timestamp)
        .max(msg.timestamp)
        .saturating_mul(4)
        .saturating_add(rank)
}

impl Mergeable for ChatMessageList {
    fn merge(&mut self, remote: &Self) -> bool {
        let changed = merge_by_key(
            &mut self.messages,
            &remote.messages,
            |m| m.id.as_str(),
            message_merge_version,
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
    let pattern = crate::veilid::pattern_extractor::extract_chat_pattern(sender, content, "text");
    if let Err(e) = crate::veilid::sample_collector::collect_chat(pattern) {
        dioxus::logger::tracing::debug!("failed to collect chat pattern: {:?}", e);
    }
}

// ── ID generation ────────────────────────────────────────────────────

static INSTANCE_COUNTER: AtomicU64 = AtomicU64::new(0);
static CACHED_PID: OnceLock<u32> = OnceLock::new();

fn cached_pid() -> u32 {
    *CACHED_PID.get_or_init(|| {
        #[cfg(not(target_arch = "wasm32"))]
        { std::process::id() }
        #[cfg(target_arch = "wasm32")]
        { 0 }
    })
}

fn generate_id() -> String {
    let ts = now_epoch_millis();
    let instance = INSTANCE_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{ts:016x}{:08x}{instance:08x}", cached_pid())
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
            entry.timestamp().set(msg.timestamp);
            entry.delivery().set(msg.delivery.into());
            entry.read_at().set(msg.delivery.read_at().unwrap_or(0));
        }
    })
}

fn unpack_message_list(bytes: &[u8]) -> Result<(ChatMessageList, u32)> {
    unpack::<chat_capnp::ChatMessageList, _>(bytes, |root| {
        let list = root.messages().get();
        let mut messages = Vec::with_capacity(list.len() as usize);
        for i in 0..list.len() {
            let msg = list.at(i);
            let delivery = match msg.delivery()? {
                chat_capnp::DeliveryState::Pending => DeliveryState::Pending,
                chat_capnp::DeliveryState::Delivered => DeliveryState::Delivered,
                chat_capnp::DeliveryState::Read => DeliveryState::Read { at: msg.read_at() },
            };
            messages.push(ChatMessage {
                id: msg.id().get().as_str()?.to_string(),
                sender_username: msg.sender_username().get().as_str()?.to_string(),
                content: msg.content().get().as_str()?.to_string(),
                timestamp: msg.timestamp(),
                delivery,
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
