//! Participant feed and message page models for group chat.

use crate::{
    helpers::capnp::{capnp_enum_convert, pack, unpack},
    models::generated::group_chat_capnp,
};
use anyhow::Result;
use autosurgeon::{Hydrate, Reconcile};
use dioxus::logger::tracing::warn;

/// Current schema version for `ParticipantFeedMeta`.
const FEED_SCHEMA_VERSION: u32 = 1;


// ── Enums ──────────────────────────────────────────────────────────────────

/// The kind of a feed message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Reconcile, Hydrate)]
pub enum MessageKind {
    #[default]
    Text,
    System,
}

capnp_enum_convert!(MessageKind => group_chat_capnp::MessageKind {
    Text,
    System,
});

// ── Models ─────────────────────────────────────────────────────────────────

/// A single message within a participant feed.
#[derive(Debug, Clone, PartialEq, Eq, Reconcile, Hydrate)]
pub struct FeedMessage {
    pub seq: u64,
    pub sender_username: String,
    pub content: String,
    pub timestamp: u64,
    pub kind: MessageKind,
}


/// Metadata for a participant's feed record.
#[derive(Debug, Clone, Default, PartialEq, Eq, Reconcile, Hydrate)]
pub struct ParticipantFeedMeta {
    pub last_seq: u64,
    pub last_message_at: u64,
}

/// A page of messages stored in its own DHT record, linked backwards.
#[derive(Debug, Clone, Default, Reconcile, Hydrate)]
pub struct MessagePage {
    pub messages: Vec<FeedMessage>,
    pub prev_page_key: String,
    pub page_seq_start: u64,
    pub page_seq_end: u64,
}

impl MessagePage {
    /// Appends a message and updates `page_seq_end`.
    pub fn add_message(&mut self, msg: FeedMessage) {
        collect_chat_sample(&msg.sender_username, &msg.content);
        self.page_seq_end = msg.seq;
        self.messages.push(msg);
    }
}

// ── Sample collection ──────────────────────────────────────────────────────

fn collect_chat_sample(sender: &str, content: &str) {
    let pattern = crate::compression::patterns::extract_chat_pattern(sender, content, "text");
    if let Err(e) = crate::compression::samples::collect_chat(pattern) {
        warn!("Chat sample collection failed: {e}");
    }
}

// ── Cap'n Proto helpers ────────────────────────────────────────────────────

pub fn pack_feed_meta(m: &ParticipantFeedMeta) -> Result<Vec<u8>> {
    pack::<group_chat_capnp::ParticipantFeedMeta>(|mut root| {
        root.schema_version().set(FEED_SCHEMA_VERSION);
        root.last_seq().set(m.last_seq);
        root.last_message_at().set(m.last_message_at);
    })
}

pub fn unpack_feed_meta(bytes: &[u8]) -> Result<(ParticipantFeedMeta, u32)> {
    unpack::<group_chat_capnp::ParticipantFeedMeta, _>(bytes, |root| {
        Ok((
            ParticipantFeedMeta {
                last_seq: root.last_seq(),
                last_message_at: root.last_message_at(),
            },
            root.schema_version(),
        ))
    })
}


