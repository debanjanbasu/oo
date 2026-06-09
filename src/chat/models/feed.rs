//! Participant feed and message page models for group chat.

use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    sync::{Arc, atomic::{AtomicU64, Ordering}},
};

use crate::helpers::async_utils::now_epoch_millis;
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
    #[autosurgeon(with = "arc_str")]
    pub sender_username: Arc<str>,
    #[autosurgeon(with = "arc_str")]
    pub content: Arc<str>,
    pub timestamp: u64,
    pub kind: MessageKind,
    /// Unique message ID (hex-encoded u128). Generated on send, used for cross-device dedup.
    #[autosurgeon(with = "arc_str")]
    pub msg_id: Arc<str>,
}

/// Custom autosurgeon reconcile/hydrate for `Arc<str>` fields.
mod arc_str {
    use std::sync::Arc;

    use autosurgeon::{HydrateError, Prop, ReadDoc, Reconciler};

    #[allow(clippy::needless_pass_by_value)] // Signature dictated by autosurgeon `with` contract.
    pub(super) fn hydrate<D: ReadDoc>(
        doc: &D,
        obj: &automerge::ObjId,
        prop: Prop<'_>,
    ) -> Result<Arc<str>, HydrateError> {
        use automerge::{ScalarValue, Value};
        match doc.get(obj, &prop)? {
            Some((Value::Scalar(v), _)) => match v.as_ref() {
                ScalarValue::Str(s) => Ok(Arc::from(s.as_str())),
                other => Err(HydrateError::unexpected("a string", format!("{other:?}"))),
            },
            Some((other, _)) => Err(HydrateError::unexpected("a string", format!("{other:?}"))),
            None => Err(HydrateError::unexpected("a string", "nothing".to_string())),
        }
    }

    pub(super) fn reconcile<R: Reconciler>(
        value: &Arc<str>,
        mut reconciler: R,
    ) -> Result<(), R::Error> {
        reconciler.str(value.as_ref())
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum MessageDedupKey {
    MessageId(u128),
    Legacy {
        sender_hash: u64,
        seq: u64,
        timestamp: u64,
        content_hash: u64,
    },
}

fn stable_hash(value: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

pub fn message_dedup_key(message: &FeedMessage, sender_hint: Option<&str>) -> MessageDedupKey {
    if !message.msg_id.is_empty() {
        return MessageDedupKey::MessageId(
            u128::from_str_radix(&message.msg_id, 16)
                .unwrap_or_else(|_| u128::from(stable_hash(&message.msg_id))),
        );
    }
    MessageDedupKey::Legacy {
        sender_hash: stable_hash(sender_hint.unwrap_or(&message.sender_username)),
        seq: message.seq,
        timestamp: message.timestamp,
        content_hash: stable_hash(&message.content),
    }
}

pub fn message_sort_key(message: &FeedMessage) -> (u64, u64, u64, u64, u64) {
    (
        message.timestamp,
        message.seq,
        stable_hash(&message.sender_username),
        stable_hash(&message.msg_id),
        stable_hash(&message.content),
    )
}

pub fn sort_messages(messages: &mut [FeedMessage]) {
    messages.sort_by_key(message_sort_key);
}

pub fn message_seq_bounds(messages: &[FeedMessage]) -> (u64, u64) {
    let mut seq_start = 0;
    let mut seq_end = 0;
    for message in messages {
        if seq_start == 0 || message.seq < seq_start {
            seq_start = message.seq;
        }
        seq_end = seq_end.max(message.seq);
    }
    (seq_start, seq_end)
}

/// Generates a unique 32-char hex message ID from timestamp + monotonic counter.
pub fn generate_msg_id() -> Arc<str> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let ts = now_epoch_millis();
    let counter = COUNTER.fetch_add(1, Ordering::Relaxed);
    Arc::from(format!("{ts:016x}{counter:016x}").as_str())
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

pub fn record_chat_sample(sender: &str, content: &str) {
    let pattern = crate::compression::patterns::extract_chat_pattern(sender, content);
    crate::nonfatal!("chat.feed", "Chat sample collection failed", crate::compression::samples::collect_chat(pattern));
}
