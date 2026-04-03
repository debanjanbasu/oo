//! Participant feed and message page models for group chat.

use crate::{
    helpers::capnp::{capnp_enum_convert, pack, unpack},
    models::generated::group_chat_capnp,
    veilid::table_store::Table,
};
use anyhow::Result;
use autosurgeon::{Hydrate, Reconcile};

/// Subkey within the participant feed record for feed metadata.
pub const SUBKEY_FEED_META: u32 = 0;

/// Expected subkeys for participant feed DHT record (DFLT(2) — meta + reserved).
pub const FEED_EXPECTED_SUBKEYS: u16 = 2;

/// Subkey within a message page DHT record for the page payload.
pub const SUBKEY_PAGE_DATA: u32 = 0;

/// Current schema version for `ParticipantFeedMeta`.
const FEED_SCHEMA_VERSION: u32 = 1;

/// Current schema version for `MessagePage`.
const PAGE_SCHEMA_VERSION: u32 = 1;

/// Approximate byte budget per page before splitting into a new DHT record.
const MAX_PAGE_BYTES: usize = 24_000;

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
    pub head_page_key: String,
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
    /// Returns `true` when the packed representation would exceed ~24 KB.
    pub fn is_full(&self) -> bool {
        pack_message_page(self).is_ok_and(|buf| buf.len() >= MAX_PAGE_BYTES)
    }

    /// Appends a message and updates `page_seq_end`.
    pub fn add_message(&mut self, msg: FeedMessage) {
        collect_chat_sample(&msg.sender_username, &msg.content);
        self.page_seq_end = msg.seq;
        self.messages.push(msg);
    }
}

// ── Local storage helpers ──────────────────────────────────────────────────

/// Table name for local feed metadata.
const FEED_META_TABLE: &str = "oo_chat_feed_meta";
/// Table name for local head pages.
const FEED_PAGE_TABLE: &str = "oo_chat_feed_pages";

impl ParticipantFeedMeta {
    /// Load feed metadata from local `TableDB`.
    pub async fn load_local_meta(key: &[u8]) -> Result<Self> {
        let table = Table::open(FEED_META_TABLE, 1).await?;
        let Some(bytes) = table.load_opt(0, key).await? else {
            return Ok(Self::default());
        };
        let (meta, _version) = unpack_feed_meta(&bytes)?;
        Ok(meta)
    }

    /// Save feed metadata to local `TableDB`.
    pub async fn save_local_meta(&self, key: &[u8]) -> Result<()> {
        let buf = pack_feed_meta(self)?;
        Table::open(FEED_META_TABLE, 1).await?.store(0, key, &buf).await
    }
}

impl MessagePage {
    /// Load the head page from local `TableDB`.
    pub async fn load_local_page(key: &[u8]) -> Result<Self> {
        let table = Table::open(FEED_PAGE_TABLE, 1).await?;
        let Some(bytes) = table.load_opt(0, key).await? else {
            return Ok(Self::default());
        };
        let (page, _version) = unpack_message_page(&bytes)?;
        Ok(page)
    }

    /// Save the head page to local `TableDB`.
    pub async fn save_local_page(&self, key: &[u8]) -> Result<()> {
        let buf = pack_message_page(self)?;
        Table::open(FEED_PAGE_TABLE, 1).await?.store(0, key, &buf).await
    }
}

// ── Sample collection ──────────────────────────────────────────────────────

fn collect_chat_sample(sender: &str, content: &str) {
    let pattern = crate::compression::patterns::extract_chat_pattern(sender, content, "text");
    if let Err(e) = crate::compression::samples::collect_chat(pattern) {
        dioxus::logger::tracing::debug!("failed to collect chat pattern: {:?}", e);
    }
}

// ── Cap'n Proto helpers ────────────────────────────────────────────────────

pub fn pack_feed_meta(m: &ParticipantFeedMeta) -> Result<Vec<u8>> {
    pack::<group_chat_capnp::ParticipantFeedMeta>(|mut root| {
        root.schema_version().set(FEED_SCHEMA_VERSION);
        root.last_seq().set(m.last_seq);
        root.head_page_key().set_str(&m.head_page_key);
        root.last_message_at().set(m.last_message_at);
    })
}

pub fn unpack_feed_meta(bytes: &[u8]) -> Result<(ParticipantFeedMeta, u32)> {
    unpack::<group_chat_capnp::ParticipantFeedMeta, _>(bytes, |root| {
        Ok((
            ParticipantFeedMeta {
                last_seq: root.last_seq(),
                head_page_key: root.head_page_key().get().as_str()?.to_string(),
                last_message_at: root.last_message_at(),
            },
            root.schema_version(),
        ))
    })
}

pub fn pack_message_page(p: &MessagePage) -> Result<Vec<u8>> {
    pack::<group_chat_capnp::MessagePage>(|mut root| {
        root.schema_version().set(PAGE_SCHEMA_VERSION);
        root.prev_page_key().set_str(&p.prev_page_key);
        root.page_seq_start().set(p.page_seq_start);
        root.page_seq_end().set(p.page_seq_end);
        #[allow(clippy::cast_possible_truncation)]
        let len = p.messages.len() as u32;
        let mut messages = root.messages().init(len);
        for (i, msg) in p.messages.iter().enumerate() {
            #[allow(clippy::cast_possible_truncation)]
            let idx = i as u32;
            let mut entry = messages.at(idx).get();
            entry.seq().set(msg.seq);
            entry.sender_username().set_str(&msg.sender_username);
            entry.content().set_str(&msg.content);
            entry.timestamp().set(msg.timestamp);
            entry.kind().set(msg.kind.into());
        }
    })
}

pub fn unpack_message_page(bytes: &[u8]) -> Result<(MessagePage, u32)> {
    unpack::<group_chat_capnp::MessagePage, _>(bytes, |root| {
        let list = root.messages().get();
        let mut messages = Vec::with_capacity(list.len() as usize);
        for i in 0..list.len() {
            let e = list.at(i);
            messages.push(FeedMessage {
                seq: e.seq(),
                sender_username: e.sender_username().get().as_str()?.to_string(),
                content: e.content().get().as_str()?.to_string(),
                timestamp: e.timestamp(),
                kind: MessageKind::from(e.kind()?),
            });
        }
        Ok((
            MessagePage {
                messages,
                prev_page_key: root.prev_page_key().get().as_str()?.to_string(),
                page_seq_start: root.page_seq_start(),
                page_seq_end: root.page_seq_end(),
            },
            root.schema_version(),
        ))
    })
}
