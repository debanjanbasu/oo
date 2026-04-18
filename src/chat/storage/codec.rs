use std::collections::BTreeMap;

use anyhow::{Context, Result, anyhow};

use crate::{
    chat::{
        feed::{FeedMessage, MessagePage, ParticipantFeedMeta, message_sort_key, sort_messages},
        manifest::{
            ConversationKeyRing, ConversationManifest, ConversationRoster, KeyRingEntry,
            MemberEntry,
        },
    },
    helpers::capnp::{pack, unpack},
    models::generated::{group_chat_capnp, local_conversation_capnp},
    storage::migration::migrate_and_unpack,
};

use super::{
    DecodedLocalConversation, FEED_META_SCHEMA_VERSION, FEED_META_TYPE_NAME,
    KEY_RING_SCHEMA_VERSION, KEY_RING_TYPE_NAME, LOCAL_CONV_SCHEMA_VERSION, LocalConversation,
    MANIFEST_SCHEMA_VERSION, MANIFEST_TYPE_NAME, MESSAGE_PAGE_SCHEMA_VERSION,
    MESSAGE_PAGE_TYPE_NAME, ROSTER_SCHEMA_VERSION, ROSTER_TYPE_NAME,
};

pub(super) fn pack_manifest(manifest: &ConversationManifest) -> Result<Vec<u8>> {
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

pub(super) fn pack_roster(roster: &ConversationRoster) -> Result<Vec<u8>> {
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

pub(super) fn pack_key_ring(key_ring: &ConversationKeyRing) -> Result<Vec<u8>> {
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

pub(super) fn pack_feed_meta(meta: &ParticipantFeedMeta) -> Result<Vec<u8>> {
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
                archive_key: root.archive_key().get().as_str()?.to_string(),
                archive_page_count: root.archive_page_count(),
                head_page_start_seq: root.head_page_start_seq(),
            },
            root.schema_version(),
        ))
    })
}

fn pack_message_page_parts(
    messages: &[FeedMessage],
    page_seq_start: u64,
    page_seq_end: u64,
) -> Result<Vec<u8>> {
    let message_count = u32::try_from(messages.len()).context("message count exceeds u32")?;
    pack::<group_chat_capnp::MessagePage>(|mut root| {
        root.schema_version().set(MESSAGE_PAGE_SCHEMA_VERSION);
        root.page_seq_start().set(page_seq_start);
        root.page_seq_end().set(page_seq_end);
        let mut message_list = root.messages().init(message_count);
        for (index, message) in (0..message_count).zip(messages.iter()) {
            let mut capnp_message = message_list.at(index).get();
            capnp_message.seq().set(message.seq);
            capnp_message
                .sender_username()
                .set_str(&message.sender_username);
            capnp_message.content().set_str(&message.content);
            capnp_message.timestamp().set(message.timestamp);
            capnp_message.kind().set(message.kind.into());
            capnp_message.msg_id().set_str(&message.msg_id);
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
                msg_id: message
                    .msg_id()
                    .get()
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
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

/// Packs a `LocalConversation` into a Cap'n Proto snapshot.
/// Each sub-model is individually serialized with `group_chat.capnp` and stored
/// as `Data` payloads in the `LocalConversation` envelope.
pub(super) fn pack_local_conversation(conv: &LocalConversation) -> Result<Vec<u8>> {
    let manifest_bytes = pack_manifest(&conv.manifest)?;
    let roster_bytes = pack_roster(&conv.roster)?;
    let key_ring_bytes = pack_key_ring(&conv.key_ring)?;
    let feed_meta_bytes = pack_feed_meta(&conv.my_feed_meta)?;
    let (page_seq_start, page_seq_end) = crate::chat::feed::message_seq_bounds(&conv.messages);
    let message_page_bytes = pack_message_page_parts(&conv.messages, page_seq_start, page_seq_end)?;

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
pub(super) fn unpack_local_conversation(bytes: &[u8]) -> Result<(DecodedLocalConversation, u32)> {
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
        let (mut message_page, message_page_version): (MessagePage, u32) =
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
        let normalized_message_order = normalize_message_order(&mut message_page.messages);

        let requires_rewrite = manifest_version < MANIFEST_SCHEMA_VERSION
            || roster_version < ROSTER_SCHEMA_VERSION
            || key_ring_version < KEY_RING_SCHEMA_VERSION
            || feed_meta_version < FEED_META_SCHEMA_VERSION
            || message_page_version < MESSAGE_PAGE_SCHEMA_VERSION
            || normalized_message_order;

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
