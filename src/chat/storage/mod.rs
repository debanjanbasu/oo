//! Single-table local storage for conversations.
//!
//! Replaces 6 separate `TableDB` tables (`oo_chat_manifests`, `oo_chat_rosters`,
//! `oo_chat_key_rings`, `oo_chat_conv_keys`, `oo_chat_feed_meta`,
//! `oo_chat_feed_pages`) with one `oo_conversations` table storing a
//! `LocalConversation` per manifest record key.
//!
//! Uses schema-backed snapshots:
//!   - Column 0: `LocalConversation` Cap'n Proto envelope
//!   - Embedded `Data` payloads are `group_chat.capnp` structs
//!   - Column 1 remains reserved/cleaned for historical dual-format layout

use std::collections::BTreeMap;

use anyhow::{Context, Result, anyhow};
use autosurgeon::{Hydrate, Reconcile};

use crate::{
    chat::{
        feed::{FeedMessage, MessageKind, MessagePage, ParticipantFeedMeta},
        manifest::{
            ConversationKeyRing, ConversationKind, ConversationManifest, ConversationRoster,
            KeyRingEntry, MemberEntry, MemberRole, MemberStatus,
        },
    },
    helpers::{
        capnp::{capnp_enum_convert, pack, unpack},
        migration::{enqueue_stale_rewrite, migrate_and_unpack},
        sync::{
            background_errors::report_nonfatal,
            store_trait::{COL_AUTOMERGE, COL_SNAPSHOT, DUAL_FORMAT_TABLE_COLS},
        },
    },
    models::generated::{group_chat_capnp, local_conversation_capnp},
    user::ctx::UserCtx,
    veilid::table_store::Table,
};

/// Single-table name for all conversation data.
const CONV_TABLE: &str = "oo_conversations";

/// Current schema version for the `LocalConversation` Cap'n Proto struct.
const LOCAL_CONV_SCHEMA_VERSION: u32 = 1;
const LOCAL_CONV_TYPE_NAME: &str = "LocalConversation";
const MANIFEST_SCHEMA_VERSION: u32 = 1;
const MANIFEST_TYPE_NAME: &str = "GroupChat.ConversationManifest";
const ROSTER_SCHEMA_VERSION: u32 = 1;
const ROSTER_TYPE_NAME: &str = "GroupChat.ConversationRoster";
const KEY_RING_SCHEMA_VERSION: u32 = 1;
const KEY_RING_TYPE_NAME: &str = "GroupChat.ConversationKeyRing";
const FEED_META_SCHEMA_VERSION: u32 = 1;
const FEED_META_TYPE_NAME: &str = "GroupChat.ParticipantFeedMeta";
const MESSAGE_PAGE_SCHEMA_VERSION: u32 = 1;
const MESSAGE_PAGE_TYPE_NAME: &str = "GroupChat.MessagePage";

capnp_enum_convert!(ConversationKind => group_chat_capnp::ConversationKind {
    Direct,
    Group,
});
capnp_enum_convert!(MemberRole => group_chat_capnp::MemberRole {
    Owner,
    Admin,
    Member,
});
capnp_enum_convert!(MemberStatus => group_chat_capnp::MemberStatus {
    Invited,
    Active,
    Removed,
    Left,
});
capnp_enum_convert!(MessageKind => group_chat_capnp::MessageKind {
    Text,
    System,
});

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
        Self {
            conv_key_bytes: Self::secret_to_bytes(secret),
            ..Self::default()
        }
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
    pub fn as_message_page(&self) -> super::models::feed::MessagePage {
        let page_seq_end = self.messages.last().map_or(0, |m| m.seq);
        super::models::feed::MessagePage {
            messages: self.messages.clone(),
            page_seq_start: 0,
            page_seq_end,
        }
    }
}

// ── Cap'n Proto serialization ─────────────────────────────────────────────

fn pack_manifest(manifest: &ConversationManifest) -> Result<Vec<u8>> {
    pack::<group_chat_capnp::ConversationManifest>(|mut root| {
        root.schema_version().set(MANIFEST_SCHEMA_VERSION);
        root.title().set_str(&manifest.title);
        root.kind().set(manifest.kind.into());
        root.owner_identity_key()
            .set_str(&manifest.owner_identity_key);
        root.created_at().set(manifest.created_at);
    })
}

fn unpack_manifest(bytes: &[u8]) -> Result<(ConversationManifest, u32)> {
    unpack::<group_chat_capnp::ConversationManifest, _>(bytes, |root| {
        let kind = root
            .kind()
            .map_err(|_| anyhow!("invalid conversation kind"))?
            .into();
        Ok((
            ConversationManifest {
                title: root.title().get().as_str()?.to_string(),
                kind,
                owner_identity_key: root.owner_identity_key().get().as_str()?.to_string(),
                created_at: root.created_at(),
            },
            root.schema_version(),
        ))
    })
}

fn pack_roster(roster: &ConversationRoster) -> Result<Vec<u8>> {
    let member_count =
        u32::try_from(roster.members.len()).context("roster member count exceeds u32")?;
    pack::<group_chat_capnp::ConversationRoster>(|mut root| {
        root.schema_version().set(ROSTER_SCHEMA_VERSION);
        root.last_updated().set(roster.last_updated);
        let mut members = root.members().init(member_count);
        for (index, member) in (0..member_count).zip(roster.members.iter()) {
            let mut entry = members.at(index).get();
            entry.username().set_str(&member.username);
            entry.identity_key().set_str(&member.identity_key);
            entry.role().set(member.role.into());
            entry.status().set(member.status.into());
            entry.joined_at().set(member.joined_at);
            entry.accepted_seq_end().set(member.accepted_seq_end);
        }
    })
}

fn unpack_roster(bytes: &[u8]) -> Result<(ConversationRoster, u32)> {
    unpack::<group_chat_capnp::ConversationRoster, _>(bytes, |root| {
        let members_capnp = root.members().get();
        let mut members = Vec::with_capacity(members_capnp.len() as usize);
        for i in 0..members_capnp.len() {
            let entry = members_capnp.at(i);
            let role = entry
                .role()
                .map_err(|_| anyhow!("invalid member role"))?
                .into();
            let status = entry
                .status()
                .map_err(|_| anyhow!("invalid member status"))?
                .into();
            members.push(MemberEntry {
                username: entry.username().get().as_str()?.to_string(),
                identity_key: entry.identity_key().get().as_str()?.to_string(),
                role,
                status,
                joined_at: entry.joined_at(),
                accepted_seq_end: entry.accepted_seq_end(),
            });
        }
        Ok((
            ConversationRoster {
                members,
                last_updated: root.last_updated(),
            },
            root.schema_version(),
        ))
    })
}

fn pack_key_ring(key_ring: &ConversationKeyRing) -> Result<Vec<u8>> {
    let entry_count =
        u32::try_from(key_ring.entries.len()).context("key ring entry count exceeds u32")?;
    pack::<group_chat_capnp::ConversationKeyRing>(|mut root| {
        root.schema_version().set(KEY_RING_SCHEMA_VERSION);
        root.owner_identity_key()
            .set_str(&key_ring.owner_identity_key);
        let mut entries = root.entries().init(entry_count);
        for (index, entry) in (0..entry_count).zip(key_ring.entries.values()) {
            let mut capnp_entry = entries.at(index).get();
            capnp_entry.identity_key().set_str(&entry.identity_key);
            capnp_entry.wrapped_key().set_slice(&entry.wrapped_key);
        }
    })
}

fn unpack_key_ring(bytes: &[u8]) -> Result<(ConversationKeyRing, u32)> {
    unpack::<group_chat_capnp::ConversationKeyRing, _>(bytes, |root| {
        let entries_capnp = root.entries().get();
        let mut entries = BTreeMap::new();
        for i in 0..entries_capnp.len() {
            let entry = entries_capnp.at(i);
            let identity_key = entry.identity_key().get().as_str()?.to_string();
            entries.insert(
                identity_key.clone(),
                KeyRingEntry {
                    identity_key,
                    wrapped_key: entry.wrapped_key().get().as_slice().to_vec(),
                },
            );
        }
        Ok((
            ConversationKeyRing {
                entries,
                owner_identity_key: root.owner_identity_key().get().as_str()?.to_string(),
            },
            root.schema_version(),
        ))
    })
}

fn pack_feed_meta(meta: &ParticipantFeedMeta) -> Result<Vec<u8>> {
    pack::<group_chat_capnp::ParticipantFeedMeta>(|mut root| {
        root.schema_version().set(FEED_META_SCHEMA_VERSION);
        root.last_seq().set(meta.last_seq);
        root.last_message_at().set(meta.last_message_at);
        root.archive_key().set_str(&meta.archive_key);
        root.archive_page_count().set(meta.archive_page_count);
        root.head_page_start_seq().set(meta.head_page_start_seq);
    })
}

fn unpack_feed_meta(bytes: &[u8]) -> Result<(ParticipantFeedMeta, u32)> {
    unpack::<group_chat_capnp::ParticipantFeedMeta, _>(bytes, |root| {
        Ok((
            ParticipantFeedMeta {
                last_seq: root.last_seq(),
                last_message_at: root.last_message_at(),
                archive_key: root.archive_key().get().as_str().unwrap_or_default().to_string(),
                archive_page_count: root.archive_page_count(),
                head_page_start_seq: root.head_page_start_seq(),
            },
            root.schema_version(),
        ))
    })
}

fn pack_message_page(page: &MessagePage) -> Result<Vec<u8>> {
    let message_count = u32::try_from(page.messages.len()).context("message count exceeds u32")?;
    pack::<group_chat_capnp::MessagePage>(|mut root| {
        root.schema_version().set(MESSAGE_PAGE_SCHEMA_VERSION);
        root.page_seq_start().set(page.page_seq_start);
        root.page_seq_end().set(page.page_seq_end);
        let mut messages = root.messages().init(message_count);
        for (index, message) in (0..message_count).zip(page.messages.iter()) {
            let mut capnp_message = messages.at(index).get();
            capnp_message.seq().set(message.seq);
            capnp_message
                .sender_username()
                .set_str(&message.sender_username);
            capnp_message.content().set_str(&message.content);
            capnp_message.timestamp().set(message.timestamp);
            capnp_message.kind().set(message.kind.into());
        }
    })
}

fn unpack_message_page(bytes: &[u8]) -> Result<(MessagePage, u32)> {
    unpack::<group_chat_capnp::MessagePage, _>(bytes, |root| {
        let messages_capnp = root.messages().get();
        let mut messages = Vec::with_capacity(messages_capnp.len() as usize);
        for i in 0..messages_capnp.len() {
            let message = messages_capnp.at(i);
            let kind = message
                .kind()
                .map_err(|_| anyhow!("invalid message kind"))?
                .into();
            messages.push(FeedMessage {
                seq: message.seq(),
                sender_username: message.sender_username().get().as_str()?.to_string(),
                content: message.content().get().as_str()?.to_string(),
                timestamp: message.timestamp(),
                kind,
            });
        }
        Ok((
            MessagePage {
                messages,
                page_seq_start: root.page_seq_start(),
                page_seq_end: root.page_seq_end(),
            },
            root.schema_version(),
        ))
    })
}

#[derive(Debug, Clone)]
struct DecodedLocalConversation {
    conversation: LocalConversation,
    requires_rewrite: bool,
}

/// Packs a `LocalConversation` into a Cap'n Proto snapshot.
/// Each sub-model is individually serialized with `group_chat.capnp` and stored
/// as `Data` payloads in the `LocalConversation` envelope.
fn pack_local_conversation(conv: &LocalConversation) -> Result<Vec<u8>> {
    let manifest_bytes = pack_manifest(&conv.manifest)?;
    let roster_bytes = pack_roster(&conv.roster)?;
    let key_ring_bytes = pack_key_ring(&conv.key_ring)?;
    let feed_meta_bytes = pack_feed_meta(&conv.my_feed_meta)?;
    let page = conv.as_message_page();
    let message_page_bytes = pack_message_page(&page)?;

    pack::<local_conversation_capnp::LocalConversation>(|mut root| {
        root.schema_version().set(LOCAL_CONV_SCHEMA_VERSION);
        root.manifest().set_slice(&manifest_bytes);
        root.roster().set_slice(&roster_bytes);
        root.key_ring().set_slice(&key_ring_bytes);
        root.conv_key_bytes().set_slice(&conv.conv_key_bytes);
        root.my_feed_meta().set_slice(&feed_meta_bytes);
        root.message_page().set_slice(&message_page_bytes);
    })
}

/// Unpacks a Cap'n Proto snapshot into a `LocalConversation` and its stored schema version.
fn unpack_local_conversation(bytes: &[u8]) -> Result<(DecodedLocalConversation, u32)> {
    unpack::<local_conversation_capnp::LocalConversation, _>(bytes, |root| {
        let version = root.schema_version();
        let manifest_data = root.manifest().get().as_slice();
        let (manifest, manifest_version): (ConversationManifest, u32) = if manifest_data.is_empty()
        {
            (
                ConversationManifest::new_direct("", ""),
                MANIFEST_SCHEMA_VERSION,
            )
        } else {
            migrate_and_unpack(
                MANIFEST_TYPE_NAME,
                MANIFEST_SCHEMA_VERSION,
                manifest_data,
                unpack_manifest,
            )?
        };

        let roster_data = root.roster().get().as_slice();
        let (roster, roster_version): (ConversationRoster, u32) = if roster_data.is_empty() {
            (ConversationRoster::default(), ROSTER_SCHEMA_VERSION)
        } else {
            migrate_and_unpack(
                ROSTER_TYPE_NAME,
                ROSTER_SCHEMA_VERSION,
                roster_data,
                unpack_roster,
            )?
        };

        let key_ring_data = root.key_ring().get().as_slice();
        let (key_ring, key_ring_version): (ConversationKeyRing, u32) = if key_ring_data.is_empty() {
            (ConversationKeyRing::default(), KEY_RING_SCHEMA_VERSION)
        } else {
            migrate_and_unpack(
                KEY_RING_TYPE_NAME,
                KEY_RING_SCHEMA_VERSION,
                key_ring_data,
                unpack_key_ring,
            )?
        };

        let conv_key_bytes = root.conv_key_bytes().get().as_slice().to_vec();

        let feed_meta_data = root.my_feed_meta().get().as_slice();
        let (my_feed_meta, feed_meta_version): (ParticipantFeedMeta, u32) =
            if feed_meta_data.is_empty() {
                (ParticipantFeedMeta::default(), FEED_META_SCHEMA_VERSION)
            } else {
                migrate_and_unpack(
                    FEED_META_TYPE_NAME,
                    FEED_META_SCHEMA_VERSION,
                    feed_meta_data,
                    unpack_feed_meta,
                )?
            };

        let message_page_data = root.message_page().get().as_slice();
        let (message_page, message_page_version): (MessagePage, u32) =
            if message_page_data.is_empty() {
                (MessagePage::default(), MESSAGE_PAGE_SCHEMA_VERSION)
            } else {
                migrate_and_unpack(
                    MESSAGE_PAGE_TYPE_NAME,
                    MESSAGE_PAGE_SCHEMA_VERSION,
                    message_page_data,
                    unpack_message_page,
                )?
            };

        let requires_rewrite = manifest_version < MANIFEST_SCHEMA_VERSION
            || roster_version < ROSTER_SCHEMA_VERSION
            || key_ring_version < KEY_RING_SCHEMA_VERSION
            || feed_meta_version < FEED_META_SCHEMA_VERSION
            || message_page_version < MESSAGE_PAGE_SCHEMA_VERSION;

        Ok((
            DecodedLocalConversation {
                conversation: LocalConversation {
                    manifest,
                    roster,
                    key_ring,
                    conv_key_bytes,
                    my_feed_meta,
                    messages: message_page.messages,
                },
                requires_rewrite,
            },
            version,
        ))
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

async fn load_with_key(key: &[u8]) -> Result<LocalConversation> {
    let table = Table::open(CONV_TABLE, DUAL_FORMAT_TABLE_COLS).await?;
    if let Some(bytes) = table.load_opt(COL_SNAPSHOT, key).await? {
        let (decoded, version) = migrate_and_unpack(
            LOCAL_CONV_TYPE_NAME,
            LOCAL_CONV_SCHEMA_VERSION,
            &bytes,
            unpack_local_conversation,
        )?;
        if version < LOCAL_CONV_SCHEMA_VERSION || decoded.requires_rewrite {
            enqueue_stale_rewrite(
                CONV_TABLE,
                DUAL_FORMAT_TABLE_COLS,
                COL_SNAPSHOT,
                key.to_vec(),
                pack_local_conversation(&decoded.conversation)?,
                LOCAL_CONV_TYPE_NAME,
            );
        }
        return Ok(decoded.conversation);
    }
    Ok(LocalConversation::default())
}

async fn save_with_key(key: &[u8], conv: &LocalConversation) -> Result<()> {
    save_with_key_owned(key, conv.clone()).await
}

async fn save_with_key_owned(key: &[u8], conv: LocalConversation) -> Result<()> {
    let snapshot =
        crate::helpers::async_utils::spawn_blocking(move || pack_local_conversation(&conv))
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
pub async fn save_for_account(
    account_id: &str,
    manifest_key: &str,
    conv: &LocalConversation,
) -> Result<()> {
    save_with_key(&storage_key(account_id, manifest_key), conv).await
}

/// Save for a specific account by consuming the conversation value.
/// Useful in merge pipelines where the merged value is already owned.
pub async fn save_for_account_owned(
    account_id: &str,
    manifest_key: &str,
    conv: LocalConversation,
) -> Result<()> {
    save_with_key_owned(&storage_key(account_id, manifest_key), conv).await
}

/// Delete a single conversation for a specific account.
pub async fn delete_for_account(account_id: &str, manifest_key: &str) -> Result<()> {
    let key = storage_key(account_id, manifest_key);
    let table = Table::open(CONV_TABLE, DUAL_FORMAT_TABLE_COLS).await?;
    table.delete(COL_SNAPSHOT, &key).await?;
    // Best-effort clean automerge column as well.
    if let Err(e) = table.delete(COL_AUTOMERGE, &key).await {
        report_nonfatal(
            "chat.local_store",
            "Failed to delete automerge column for conversation",
            e,
        );
    }
    Ok(())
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
