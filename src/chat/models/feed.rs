//! Participant feed and message page models for group chat.

use std::sync::atomic::{AtomicU64, Ordering};

use crate::{helpers::async_utils::now_epoch_millis, storage::background_errors::report_nonfatal};
use autosurgeon::{Hydrate, Reconcile};

// ── Enums ──────────────────────────────────────────────────────────────────

/// The kind of a feed message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Reconcile, Hydrate)]
pub enum MessageKind {
    #[default]
    Text,
    System,
}

// ── Models ─────────────────────────────────────────────────────────────────

/// A single message within a participant feed.
#[derive(Debug, Clone, PartialEq, Eq, Reconcile, Hydrate)]
pub struct FeedMessage {
    pub seq: u64,
    pub sender_username: String,
    pub content: String,
    pub timestamp: u64,
    pub kind: MessageKind,
    /// Unique message ID (hex-encoded u128). Generated on send, used for cross-device dedup.
    pub msg_id: String,
}

/// Generates a unique 32-char hex message ID from timestamp + monotonic counter.
pub fn generate_msg_id() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let ts = now_epoch_millis();
    let counter = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{ts:016x}{counter:016x}")
}

/// Metadata for a participant's feed record.
#[derive(Debug, Clone, Default, PartialEq, Eq, Reconcile, Hydrate)]
pub struct ParticipantFeedMeta {
    pub last_seq: u64,
    pub last_message_at: u64,
    pub archive_key: String,
    pub archive_page_count: u32,
    pub head_page_start_seq: u64,
}

/// A page of messages stored in a DHT subkey.
#[derive(Debug, Clone, Default, Reconcile, Hydrate)]
pub struct MessagePage {
    pub messages: Vec<FeedMessage>,
    pub page_seq_start: u64,
    pub page_seq_end: u64,
}

/// Index stored in archive DFLT subkey 0 — tracks page count and chain pointer.
#[derive(Debug, Clone, Default, Reconcile, Hydrate)]
pub struct ArchiveIndex {
    pub page_count: u32,
    pub next_archive_key: String,
    pub seq_ranges: Vec<SeqRange>,
}

/// Sequence range for a single archive page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Reconcile, Hydrate)]
pub struct SeqRange {
    pub start: u64,
    pub end: u64,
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
    let pattern = crate::compression::patterns::extract_chat_pattern(sender, content);
    if let Err(e) = crate::compression::samples::collect_chat(pattern) {
        report_nonfatal("chat.feed", "Chat sample collection failed", e);
    }
}
