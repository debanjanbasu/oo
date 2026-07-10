use std::{collections::BTreeMap, sync::Arc};

use anyhow::{Result, anyhow};

use crate::{
    chat::{
        feed::{FeedMessage, MessagePage, ParticipantFeedMeta, message_sort_key, sort_messages},
        manifest::{
            ConversationKeyRing, ConversationManifest, ConversationRoster, KeyRingEntry,
            MemberEntry,
        },
    },
    helpers::capnp::unpack,
    models::generated::{group_chat_capnp, local_conversation_capnp},
    storage::migration::migrate_and_unpack,
};

use super::{
    DecodedLocalConversation, FEED_META_SCHEMA_VERSION, FEED_META_TYPE_NAME,
    KEY_RING_SCHEMA_VERSION, KEY_RING_TYPE_NAME, LocalConversation, MANIFEST_SCHEMA_VERSION,
    MANIFEST_TYPE_NAME, MESSAGE_PAGE_SCHEMA_VERSION, MESSAGE_PAGE_TYPE_NAME, ROSTER_SCHEMA_VERSION,
    ROSTER_TYPE_NAME,
    CachedEntry, SubModelCache,
};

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

fn unpack_feed_meta(bytes: &[u8]) -> Result<(ParticipantFeedMeta, u32)> {
    unpack::<group_chat_capnp::ParticipantFeedMeta, _>(bytes, |root| {
        Ok((
            ParticipantFeedMeta {
                last_seq: root.last_seq(),
                last_message_at: root.last_message_at(),
                archive_key: root.archive_key().get().as_str()?.to_string(),
                archive_page_count: root.archive_page_count(),
                head_page_start_seq: root.head_page_start_seq(),
            },
            root.schema_version(),
        ))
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
                sender_username: Arc::from(message.sender_username().get().as_str()?),
                content: Arc::from(message.content().get().as_str()?),
                timestamp: message.timestamp(),
                kind,
                msg_id: Arc::from(
                    message.msg_id().get().as_str().unwrap_or_default(),
                ),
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

fn normalize_message_order(messages: &mut [FeedMessage]) -> bool {
    if messages.is_sorted_by_key(message_sort_key) {
        return false;
    }
    sort_messages(messages);
    true
}

/// Builds a cache entry from raw bytes when the stored schema version matches
/// the current version. Returns `None` for stale or empty data.
fn seed_cache_entry<T: Clone>(
    value: &T,
    raw_bytes: &[u8],
    stored_version: u32,
    current_version: u32,
) -> Option<CachedEntry<T>> {
    if stored_version == current_version && !raw_bytes.is_empty() {
        Some(CachedEntry {
            snapshot: value.clone(),
            bytes: raw_bytes.to_vec(),
        })
    } else {
        None
    }
}

/// Decodes a stored sub-model, returning its default at the current schema
/// version when the raw bytes are empty, and otherwise migrating + unpacking.
fn decode_submodel<T>(
    data: &[u8],
    type_name: &'static str,
    schema_version: u32,
    default_fn: impl FnOnce() -> T,
    unpack_fn: impl Fn(&[u8]) -> Result<(T, u32)>,
) -> Result<(T, u32)> {
    if data.is_empty() {
        Ok((default_fn(), schema_version))
    } else {
        migrate_and_unpack(type_name, schema_version, data, unpack_fn)
    }
}

/// A rewrite is required when any sub-model was decoded from an older schema
/// version or the message order had to be normalized on load.
const fn compute_requires_rewrite(
    manifest_version: u32,
    roster_version: u32,
    key_ring_version: u32,
    feed_meta_version: u32,
    message_page_version: u32,
    normalized_message_order: bool,
) -> bool {
    manifest_version < MANIFEST_SCHEMA_VERSION
        || roster_version < ROSTER_SCHEMA_VERSION
        || key_ring_version < KEY_RING_SCHEMA_VERSION
        || feed_meta_version < FEED_META_SCHEMA_VERSION
        || message_page_version < MESSAGE_PAGE_SCHEMA_VERSION
        || normalized_message_order
}

pub(super) fn unpack_local_conversation(bytes: &[u8]) -> Result<(DecodedLocalConversation, u32)> {
    unpack::<local_conversation_capnp::LocalConversation, _>(bytes, |root| {
        let version = root.schema_version();

        let manifest_data = root.manifest().get().as_slice();
        let (manifest, manifest_version): (ConversationManifest, u32) = decode_submodel(
            manifest_data,
            MANIFEST_TYPE_NAME,
            MANIFEST_SCHEMA_VERSION,
            || ConversationManifest::new_direct("", ""),
            unpack_manifest,
        )?;

        let roster_data = root.roster().get().as_slice();
        let (roster, roster_version): (ConversationRoster, u32) = decode_submodel(
            roster_data,
            ROSTER_TYPE_NAME,
            ROSTER_SCHEMA_VERSION,
            ConversationRoster::default,
            unpack_roster,
        )?;

        let key_ring_data = root.key_ring().get().as_slice();
        let (key_ring, key_ring_version): (ConversationKeyRing, u32) = decode_submodel(
            key_ring_data,
            KEY_RING_TYPE_NAME,
            KEY_RING_SCHEMA_VERSION,
            ConversationKeyRing::default,
            unpack_key_ring,
        )?;

        let conv_key_bytes = root.conv_key_bytes().get().as_slice().to_vec();

        let feed_meta_data = root.my_feed_meta().get().as_slice();
        let (my_feed_meta, feed_meta_version): (ParticipantFeedMeta, u32) = decode_submodel(
            feed_meta_data,
            FEED_META_TYPE_NAME,
            FEED_META_SCHEMA_VERSION,
            ParticipantFeedMeta::default,
            unpack_feed_meta,
        )?;

        let message_page_data = root.message_page().get().as_slice();
        let (mut message_page, message_page_version): (MessagePage, u32) = decode_submodel(
            message_page_data,
            MESSAGE_PAGE_TYPE_NAME,
            MESSAGE_PAGE_SCHEMA_VERSION,
            MessagePage::default,
            unpack_message_page,
        )?;
        let normalized_message_order = normalize_message_order(&mut message_page.messages);

        let requires_rewrite = compute_requires_rewrite(
            manifest_version,
            roster_version,
            key_ring_version,
            feed_meta_version,
            message_page_version,
            normalized_message_order,
        );

        // Seed the pack cache with raw sub-model bytes from the envelope.
        // Only entries at the current schema version are cached; stale bytes
        // would be invalid after re-serialization at the current version.
        let pack_cache = SubModelCache {
            manifest: seed_cache_entry(&manifest, manifest_data, manifest_version, MANIFEST_SCHEMA_VERSION),
            roster: seed_cache_entry(&roster, roster_data, roster_version, ROSTER_SCHEMA_VERSION),
            key_ring: seed_cache_entry(&key_ring, key_ring_data, key_ring_version, KEY_RING_SCHEMA_VERSION),
            feed_meta: seed_cache_entry(&my_feed_meta, feed_meta_data, feed_meta_version, FEED_META_SCHEMA_VERSION),
        };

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
                pack_cache,
            },
            version,
        ))
    })
}
