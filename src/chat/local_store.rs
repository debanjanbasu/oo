//! Single-table local storage for conversations.
//!
//! Replaces 6 separate `TableDB` tables (`oo_chat_manifests`, `oo_chat_rosters`,
//! `oo_chat_key_rings`, `oo_chat_conv_keys`, `oo_chat_feed_meta`,
//! `oo_chat_feed_pages`) with one `oo_conversations` table storing a
//! `LocalConversation` per manifest record key.

use anyhow::Result;

use crate::{
    helpers::{
        automerge::{from_automerge, reconcile_to_automerge},
        capnp::{pack, unpack},
    },
    chat::{
        feed::{pack_feed_meta, unpack_feed_meta, FeedMessage, MessagePage, ParticipantFeedMeta},
        manifest::{
            pack_manifest, pack_roster, unpack_manifest, unpack_roster,
            ConversationKeyRing, ConversationManifest, ConversationRoster,
        },
    },
    models::generated::local_conversation_capnp,
    veilid::table_store::Table,
};

/// Single-table name for all conversation data.
const CONV_TABLE: &str = "oo_conversations";

/// Current schema version for `LocalConversation`.
const LOCAL_CONV_VERSION: u32 = 1;

/// All conversation state cached locally, keyed by manifest record key string.
#[derive(Debug, Clone)]
pub struct LocalConversation {
    pub manifest: ConversationManifest,
    pub roster: ConversationRoster,
    pub key_ring: ConversationKeyRing,
    pub conv_key_bytes: [u8; 32],
    pub my_feed_meta: ParticipantFeedMeta,
    pub messages: Vec<FeedMessage>,
}

impl Default for LocalConversation {
    fn default() -> Self {
        Self {
            manifest: ConversationManifest::new_direct("", ""),
            roster: ConversationRoster::default(),
            key_ring: ConversationKeyRing::default(),
            conv_key_bytes: [0u8; 32],
            my_feed_meta: ParticipantFeedMeta::default(),
            messages: Vec::new(),
        }
    }
}

impl LocalConversation {
    /// Creates a `LocalConversation` with the given conversation key.
    pub fn with_conv_key(secret: &veilid_core::SharedSecret) -> Self {
        Self { conv_key_bytes: Self::secret_to_bytes(secret), ..Self::default() }
    }

    /// Sets the conversation key from a `SharedSecret`.
    pub fn set_conv_key(&mut self, secret: &veilid_core::SharedSecret) {
        self.conv_key_bytes = Self::secret_to_bytes(secret);
    }

    fn secret_to_bytes(secret: &veilid_core::SharedSecret) -> [u8; 32] {
        let b = secret.value().bytes();
        let mut out = [0u8; 32];
        let len = b.len().min(32);
        out[..len].copy_from_slice(&b[..len]);
        out
    }

    /// Returns the conversation key bytes as a `veilid_core::SharedSecret`.
    pub fn conv_secret(&self) -> veilid_core::SharedSecret {
        veilid_core::SharedSecret::new(
            veilid_core::VALID_CRYPTO_KINDS[0],
            veilid_core::BareSharedSecret::new(&self.conv_key_bytes),
        )
    }

    /// Wraps a `MessagePage` view over the stored messages.
    pub fn as_message_page(&self) -> MessagePage {
        let page_seq_end = self.messages.last().map_or(0, |m| m.seq);
        MessagePage {
            messages: self.messages.clone(),
            prev_page_key: String::new(),
            page_seq_start: 0,
            page_seq_end,
        }
    }
}

// ── Persistence ────────────────────────────────────────────────────────────

/// Load a conversation from local storage. Returns `Default` if not found.
pub async fn load(key: &str) -> Result<LocalConversation> {
    let table = Table::open(CONV_TABLE, 1).await?;
    let Some(bytes) = table.load_opt(0, key.as_bytes()).await? else {
        return Ok(LocalConversation::default());
    };
    unpack_local_conversation(&bytes)
}

/// Save a conversation to local storage.
pub async fn save(key: &str, conv: &LocalConversation) -> Result<()> {
    let buf = pack_local_conversation(conv)?;
    Table::open(CONV_TABLE, 1).await?.store(0, key.as_bytes(), &buf).await
}



// ── Serialization ──────────────────────────────────────────────────────────

fn pack_local_conversation(conv: &LocalConversation) -> Result<Vec<u8>> {
    let manifest_bytes = pack_manifest(&conv.manifest)?;
    let roster_bytes = pack_roster(&conv.roster)?;
    let key_ring_bytes = reconcile_to_automerge(None, &conv.key_ring)?;
    let feed_meta_bytes = pack_feed_meta(&conv.my_feed_meta)?;

    let page = conv.as_message_page();
    let messages_bytes = reconcile_to_automerge(None, &page)?;

    pack::<local_conversation_capnp::LocalConversation>(|mut root| {
        root.schema_version().set(LOCAL_CONV_VERSION);
        root.manifest().set_slice(&manifest_bytes);
        root.roster().set_slice(&roster_bytes);
        root.key_ring_automerge().set_slice(&key_ring_bytes);
        root.conv_key_bytes().set_slice(&conv.conv_key_bytes);
        root.my_feed_meta().set_slice(&feed_meta_bytes);
        root.messages_automerge().set_slice(&messages_bytes);
    })
}

fn unpack_local_conversation(bytes: &[u8]) -> Result<LocalConversation> {
    unpack::<local_conversation_capnp::LocalConversation, _>(bytes, |root| {
        let manifest_data = root.manifest().get().as_slice();
        let (manifest, _) = unpack_manifest(manifest_data)?;

        let roster_data = root.roster().get().as_slice();
        let (roster, _) = unpack_roster(roster_data)?;

        let key_ring_data = root.key_ring_automerge().get().as_slice();
        let key_ring: ConversationKeyRing = if key_ring_data.is_empty() {
            ConversationKeyRing::default()
        } else {
            from_automerge(key_ring_data)?
        };

        let conv_key_data = root.conv_key_bytes().get().as_slice();
        let mut conv_key_bytes = [0u8; 32];
        let copy_len = conv_key_data.len().min(32);
        conv_key_bytes[..copy_len].copy_from_slice(&conv_key_data[..copy_len]);

        let feed_meta_data = root.my_feed_meta().get().as_slice();
        let my_feed_meta = if feed_meta_data.is_empty() {
            ParticipantFeedMeta::default()
        } else {
            let (meta, _) = unpack_feed_meta(feed_meta_data)?;
            meta
        };

        let messages_data = root.messages_automerge().get().as_slice();
        let messages = if messages_data.is_empty() {
            Vec::new()
        } else {
            let page: MessagePage = from_automerge(messages_data)?;
            page.messages
        };

        Ok(LocalConversation {
            manifest,
            roster,
            key_ring,
            conv_key_bytes,
            my_feed_meta,
            messages,
        })
    })
}
