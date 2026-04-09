//! Single-table local storage for conversations.
//!
//! Replaces 6 separate `TableDB` tables (`oo_chat_manifests`, `oo_chat_rosters`,
//! `oo_chat_key_rings`, `oo_chat_conv_keys`, `oo_chat_feed_meta`,
//! `oo_chat_feed_pages`) with one `oo_conversations` table storing a
//! `LocalConversation` per manifest record key.
//!
//! Uses dual-format storage:
//!   - Column 0: Cap'n Proto snapshot for fast reads
//!   - Column 1: Automerge document for CRDT history

use anyhow::{Context, Result};
use autosurgeon::{Hydrate, Reconcile};
use crate::{
    chat::{
        feed::{FeedMessage, MessagePage, ParticipantFeedMeta},
        manifest::{ConversationKeyRing, ConversationManifest, ConversationRoster},
    },
    helpers::{
        capnp::{pack, unpack},
        sync::{
            automerge::{from_automerge, reconcile_to_automerge},
            background_errors::report_nonfatal,
            store_trait::{COL_AUTOMERGE, COL_SNAPSHOT, DUAL_FORMAT_TABLE_COLS},
        },
    },
    user::ctx::UserCtx,
    models::generated::local_conversation_capnp,
    veilid::table_store::Table,
};

/// Single-table name for all conversation data.
const CONV_TABLE: &str = "oo_conversations";

/// Current schema version for the `LocalConversation` Cap'n Proto struct.
const LOCAL_CONV_SCHEMA_VERSION: u32 = 1;

/// All conversation state cached locally, keyed by manifest record key string.
#[derive(Debug, Clone, Reconcile, Hydrate)]
pub struct LocalConversation {
    pub manifest: ConversationManifest,
    pub roster: ConversationRoster,
    pub key_ring: ConversationKeyRing,
    pub conv_key_bytes: Vec<u8>,
    pub my_feed_meta: ParticipantFeedMeta,
    pub messages: Vec<FeedMessage>,
}

impl Default for LocalConversation {
    fn default() -> Self {
        Self {
            manifest: ConversationManifest::new_direct("", ""),
            roster: ConversationRoster::default(),
            key_ring: ConversationKeyRing::default(),
            conv_key_bytes: vec![0u8; 32],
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

    fn secret_to_bytes(secret: &veilid_core::SharedSecret) -> Vec<u8> {
        let b = secret.value().bytes();
        let len = b.len().min(32);
        b[..len].to_vec()
    }

    /// Returns the conversation key bytes as a `veilid_core::SharedSecret`.
    pub fn conv_secret(&self) -> veilid_core::SharedSecret {
        let mut arr = [0u8; 32];
        let len = self.conv_key_bytes.len().min(32);
        arr[..len].copy_from_slice(&self.conv_key_bytes[..len]);
        veilid_core::SharedSecret::new(
            veilid_core::VALID_CRYPTO_KINDS[0],
            veilid_core::BareSharedSecret::new(&arr),
        )
    }

    pub fn has_conv_key(&self) -> bool {
        self.conv_key_bytes.len() == 32 && self.conv_key_bytes.iter().any(|&b| b != 0)
    }

    /// Wraps a `MessagePage` view over the stored messages.
    pub fn as_message_page(&self) -> super::feed::MessagePage {
        let page_seq_end = self.messages.last().map_or(0, |m| m.seq);
        super::feed::MessagePage {
            messages: self.messages.clone(),
            prev_page_key: String::new(),
            page_seq_start: 0,
            page_seq_end,
        }
    }
}

// ── Cap'n Proto serialization ─────────────────────────────────────────────

/// Packs a `LocalConversation` into a Cap'n Proto snapshot.
/// Each sub-model is individually serialized to automerge bytes and stored as
/// `Data` blobs in the Cap'n Proto envelope.
fn pack_local_conversation(conv: &LocalConversation) -> Result<Vec<u8>> {
    let manifest_bytes = reconcile_to_automerge(None, &conv.manifest)?;
    let roster_bytes = reconcile_to_automerge(None, &conv.roster)?;
    let key_ring_bytes = reconcile_to_automerge(None, &conv.key_ring)?;
    let feed_meta_bytes = reconcile_to_automerge(None, &conv.my_feed_meta)?;
    let page = conv.as_message_page();
    let messages_bytes = reconcile_to_automerge(None, &page)?;

    pack::<local_conversation_capnp::LocalConversation>(|mut root| {
        root.schema_version().set(LOCAL_CONV_SCHEMA_VERSION);
        root.manifest().set_slice(&manifest_bytes);
        root.roster().set_slice(&roster_bytes);
        root.key_ring_automerge().set_slice(&key_ring_bytes);
        root.conv_key_bytes().set_slice(&conv.conv_key_bytes);
        root.my_feed_meta().set_slice(&feed_meta_bytes);
        root.messages_automerge().set_slice(&messages_bytes);
    })
}

/// Unpacks a Cap'n Proto snapshot into a `LocalConversation` and its stored schema version.
fn unpack_local_conversation(bytes: &[u8]) -> Result<(LocalConversation, u32)> {
    unpack::<local_conversation_capnp::LocalConversation, _>(bytes, |root| {
        let version = root.schema_version();
        let manifest_data = root.manifest().get().as_slice();
        let manifest: ConversationManifest = if manifest_data.is_empty() {
            ConversationManifest::new_direct("", "")
        } else {
            from_automerge(manifest_data)?
        };

        let roster_data = root.roster().get().as_slice();
        let roster: ConversationRoster = if roster_data.is_empty() {
            ConversationRoster::default()
        } else {
            from_automerge(roster_data)?
        };

        let key_ring_data = root.key_ring_automerge().get().as_slice();
        let key_ring: ConversationKeyRing = if key_ring_data.is_empty() {
            ConversationKeyRing::default()
        } else {
            from_automerge(key_ring_data)?
        };

        let conv_key_bytes = root.conv_key_bytes().get().as_slice().to_vec();

        let feed_meta_data = root.my_feed_meta().get().as_slice();
        let my_feed_meta: ParticipantFeedMeta = if feed_meta_data.is_empty() {
            ParticipantFeedMeta::default()
        } else {
            from_automerge(feed_meta_data)?
        };

        let messages_data = root.messages_automerge().get().as_slice();
        let messages = if messages_data.is_empty() {
            Vec::new()
        } else {
            let page: MessagePage = from_automerge(messages_data)?;
            page.messages
        };

        Ok((LocalConversation {
            manifest,
            roster,
            key_ring,
            conv_key_bytes,
            my_feed_meta,
            messages,
        }, version))
    })
}

// ── Persistence ────────────────────────────────────────────────────────────

/// Composes a storage key scoped to the user's identity.
/// Uses `\0` separator since neither identity keys nor manifest keys contain null bytes.
fn storage_key(identity_key: &str, manifest_key: &str) -> Vec<u8> {
    let mut key = Vec::with_capacity(identity_key.len() + 1 + manifest_key.len());
    key.extend_from_slice(identity_key.as_bytes());
    key.push(0);
    key.extend_from_slice(manifest_key.as_bytes());
    key
}

fn reject_legacy_automerge_only_state(legacy_doc: Option<Vec<u8>>) -> Result<()> {
    if legacy_doc.is_some() {
        return Err(anyhow::anyhow!(
            "unsupported legacy local conversation state: snapshot missing"
        ));
    }
    Ok(())
}

async fn load_with_key(key: &[u8]) -> Result<LocalConversation> {
    let table = Table::open(CONV_TABLE, DUAL_FORMAT_TABLE_COLS).await?;
    if let Some(bytes) = table.load_opt(COL_SNAPSHOT, key).await? {
        let (conv, _version) = unpack_local_conversation(&bytes)?;
        return Ok(conv);
    }
    let legacy_doc = table.load_opt(COL_AUTOMERGE, key).await?;
    reject_legacy_automerge_only_state(legacy_doc)?;
    Ok(LocalConversation::default())
}

async fn save_with_key(key: &[u8], conv: &LocalConversation) -> Result<()> {
    let conv_clone = conv.clone();
    let snapshot = crate::helpers::async_utils::spawn_blocking(move || {
        pack_local_conversation(&conv_clone)
    })
    .await??;
    let table = Table::open(CONV_TABLE, DUAL_FORMAT_TABLE_COLS).await?;
    table.store(COL_SNAPSHOT, key, &snapshot).await
}

/// Load a conversation from local storage. Returns `Default` if not found.
/// Resolves the current user's account ID automatically.
///
/// Fast path: reads from Cap'n Proto snapshot (col 0).
pub async fn load(manifest_key: &str) -> Result<LocalConversation> {
    let ctx = UserCtx::try_current().context("Not logged in")?;
    load_with_key(&storage_key(ctx.account_id.as_ref(), manifest_key)).await
}

/// Save a conversation to local storage.
/// Resolves the current user's account ID automatically.
///
/// Writes Cap'n Proto snapshot (col 0) only for fast reads.
pub async fn save(manifest_key: &str, conv: &LocalConversation) -> Result<()> {
    let ctx = UserCtx::try_current().context("Not logged in")?;
    save_with_key(&storage_key(ctx.account_id.as_ref(), manifest_key), conv).await
}

/// Load for a specific account — used by sync queue where the operation's
/// user may differ from the current USER signal.
///
/// Fast path: Cap'n Proto snapshot (col 0).
pub async fn load_for_account(account_id: &str, manifest_key: &str) -> Result<LocalConversation> {
    load_with_key(&storage_key(account_id, manifest_key)).await
}

/// Save for a specific account — used by sync queue.
/// Writes Cap'n Proto snapshot (col 0) only.
pub async fn save_for_account(account_id: &str, manifest_key: &str, conv: &LocalConversation) -> Result<()> {
    save_with_key(&storage_key(account_id, manifest_key), conv).await
}

/// Delete all conversations for a given account. Scans all keys in the table
/// and removes those prefixed with `{account_id}\0`.
pub async fn delete_all_for_account(account_id: &str) -> Result<()> {
    let table = Table::open(CONV_TABLE, DUAL_FORMAT_TABLE_COLS).await?;
    let raw = table.raw();
    let prefix = format!("{account_id}\0");
    let prefix_bytes = prefix.as_bytes();
    for key in raw.get_keys(0).await? {
        if key.starts_with(prefix_bytes) {
            if let Err(e) = raw.delete(COL_SNAPSHOT, &key).await {
                report_nonfatal(
                    "chat.local_store",
                    "Failed to delete LocalConversation snapshot row",
                    e,
                );
            }
            if let Err(e) = raw.delete(COL_AUTOMERGE, &key).await {
                report_nonfatal(
                    "chat.local_store",
                    "Failed to delete LocalConversation automerge row",
                    e,
                );
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack_with_version(conv: &LocalConversation, version: u32) -> Result<Vec<u8>> {
        let manifest_bytes = reconcile_to_automerge(None, &conv.manifest)?;
        let roster_bytes = reconcile_to_automerge(None, &conv.roster)?;
        let key_ring_bytes = reconcile_to_automerge(None, &conv.key_ring)?;
        let feed_meta_bytes = reconcile_to_automerge(None, &conv.my_feed_meta)?;
        let page = conv.as_message_page();
        let messages_bytes = reconcile_to_automerge(None, &page)?;

        pack::<local_conversation_capnp::LocalConversation>(|mut root| {
            root.schema_version().set(version);
            root.manifest().set_slice(&manifest_bytes);
            root.roster().set_slice(&roster_bytes);
            root.key_ring_automerge().set_slice(&key_ring_bytes);
            root.conv_key_bytes().set_slice(&conv.conv_key_bytes);
            root.my_feed_meta().set_slice(&feed_meta_bytes);
            root.messages_automerge().set_slice(&messages_bytes);
        })
    }

    #[test]
    fn unpack_stale_snapshot_still_loads() {
        let conv = LocalConversation::default();
        let stale_bytes = pack_with_version(&conv, 0).expect("pack stale");
        let (loaded, _version) = unpack_local_conversation(&stale_bytes).expect("load snapshot");
        assert_eq!(loaded.conv_key_bytes, conv.conv_key_bytes);
    }

    #[test]
    fn reject_legacy_automerge_only_state_errors_when_doc_exists() {
        let err = super::reject_legacy_automerge_only_state(Some(vec![9]))
            .expect_err("legacy automerge-only state must error");
        assert!(err
            .to_string()
            .contains("unsupported legacy local conversation state"));
    }

    #[test]
    fn reject_legacy_automerge_only_state_allows_empty_state() {
        super::reject_legacy_automerge_only_state(None)
            .expect("empty state should be allowed");
    }
}
