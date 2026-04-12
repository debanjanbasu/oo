//! Chat DHT record CRUD — SMPL conversation record operations.
//!
//! Each conversation uses a single SMPL (multi-writer) DHT record. The owner
//! gets subkeys 0–2 (manifest, roster, key ring). Each member gets 2
//! subkeys (feed meta, head message page) at offset `3 + member_index * 2`.

use std::{collections::BTreeMap, sync::Arc};

use anyhow::{Context, Result};
use dioxus::logger::tracing::{info, warn};
use dioxus::prelude::ReadableExt;
use tokio::sync::Semaphore;
use veilid_core::{
    BareMemberId, DHTSchema, DHTSchemaSMPLMember, RecordKey, SharedSecret, bytes::Bytes,
};

use super::{
    record_hydration::collect_sorted_messages,
    record_sync::{conv_target_and_local, with_conv_sync_ctx},
};
use crate::{
    USER,
    chat::{
        feed::{ArchiveIndex, ParticipantFeedMeta, SeqRange},
        manifest::{
            ConvSubkey, ConversationKeyRing, ConversationManifest, ConversationRoster,
            KeyRingEntry, MemberEntry, MemberRole, MemberStatus,
        },
    },
    compression::codec::CompressionDomain,
    helpers::{
        async_utils::now_epoch_millis,
        encryption::{generate_conversation_key, unwrap_conversation_key, wrap_conversation_key},
        sync::{
            automerge::{from_automerge, reconcile_to_automerge},
            background_errors::report_nonfatal,
        },
    },
    identity::context::IdentityContext,
    models::pending_operation::PendingOperation,
    sync::pending_ops,
    veilid::core::parse_record_key,
    veilid::{store, sync_manager},
};

/// Owner subkey count in the SMPL schema (manifest, roster, key ring).
pub const OWNER_SUBKEY_COUNT: u16 = 3;

/// Subkeys per member (feed meta + head message page).
pub const MEMBER_SUBKEY_COUNT: u16 = 2;

/// Computes the feed meta subkey for a member at the given roster index.
#[allow(clippy::cast_possible_truncation)]
pub const fn member_feed_subkey(member_index: usize) -> u32 {
    OWNER_SUBKEY_COUNT as u32 + (member_index as u32) * MEMBER_SUBKEY_COUNT as u32
}

/// Computes the head page subkey for a member at the given roster index.
#[allow(clippy::cast_possible_truncation)]
pub const fn member_page_subkey(member_index: usize) -> u32 {
    member_feed_subkey(member_index) + 1
}

/// Derives a `BareMemberId` from an identity key string.
///
/// Veilid public keys are 32 bytes = `MEMBER_ID_LENGTH`, so the raw key bytes
/// are the member ID (identity mapping, no hashing).
fn identity_to_member_id(identity_key: &str) -> Result<BareMemberId> {
    let rk =
        parse_record_key(identity_key).map_err(|e| anyhow::anyhow!("invalid identity key: {e}"))?;
    Ok(BareMemberId::new(rk.ref_value().ref_key().as_ref()))
}

/// Builds all local conversation state (key ring, manifest, roster) without
/// any DHT calls. The caller is responsible for persisting the returned
/// `LocalConversation` and later bootstrapping the DHT record.
pub async fn build_local_conversation(
    my_username: &str,
    my_identity_key: &str,
    other_username: &str,
    other_identity_key: &str,
) -> Result<super::storage::LocalConversation> {
    let keypair = USER
        .read()
        .as_ref()
        .and_then(|u| u.runtime.keypair.clone())
        .context("No keypair available for conversation creation")?;

    let conv_key = generate_conversation_key().await?;

    let key_ring = ConversationKeyRing {
        entries: BTreeMap::from([
            (
                my_identity_key.to_owned(),
                KeyRingEntry {
                    identity_key: my_identity_key.to_owned(),
                    wrapped_key: wrap_conversation_key(&conv_key, &keypair, my_identity_key)
                        .await?,
                },
            ),
            (
                other_identity_key.to_owned(),
                KeyRingEntry {
                    identity_key: other_identity_key.to_owned(),
                    wrapped_key: wrap_conversation_key(&conv_key, &keypair, other_identity_key)
                        .await?,
                },
            ),
        ]),
        owner_identity_key: my_identity_key.to_owned(),
    };

    let manifest = ConversationManifest::new_direct(my_identity_key, other_username);

    let now = now_epoch_millis();
    let mut roster = ConversationRoster::default();
    roster.add_member(MemberEntry {
        username: my_username.to_owned(),
        identity_key: my_identity_key.to_owned(),
        role: MemberRole::Owner,
        status: MemberStatus::Active,
        joined_at: now,
        accepted_seq_end: 0,
    });
    roster.add_member(MemberEntry {
        username: other_username.to_owned(),
        identity_key: other_identity_key.to_owned(),
        role: MemberRole::Member,
        status: MemberStatus::Active,
        joined_at: now,
        accepted_seq_end: 0,
    });

    let mut conv = super::storage::LocalConversation::with_conv_key(&conv_key);
    conv.manifest = manifest;
    conv.roster = roster;
    conv.key_ring = key_ring;
    conv.my_feed_meta = ParticipantFeedMeta::default();

    Ok(conv)
}

/// Creates the SMPL DHT record and writes initial subkeys for a conversation
/// that was previously built locally via [`build_local_conversation`].
///
/// Idempotent: if `op.payload` already contains a record key from a prior
/// attempt, the existing DHT record is reused instead of creating a new one.
///
/// Returns the final manifest record key string so the caller (queue handler
/// in `chat_helpers`) can update `ConversationIndex` and `ContactList`.
pub async fn bootstrap_conversation_dht(
    op: &PendingOperation,
    ctx: &IdentityContext,
) -> Result<String> {
    let provisional_key = op
        .target_key
        .as_deref()
        .context("ConvRecordCreate op missing target_key (provisional key)")?;

    let account_id = ctx.user.account_id();
    let conv = super::storage::load_for_account(account_id, provisional_key).await?;
    let conv_key = conv.conv_secret();

    // Idempotent: reuse DHT record key from a prior attempt stored in payload.
    let manifest_key = if op.payload.is_empty() {
        let members: Vec<DHTSchemaSMPLMember> = conv
            .roster
            .members
            .iter()
            .map(|m| {
                Ok(DHTSchemaSMPLMember {
                    m_key: identity_to_member_id(&m.identity_key)?,
                    m_cnt: MEMBER_SUBKEY_COUNT,
                })
            })
            .collect::<Result<_>>()?;

        let schema = DHTSchema::smpl(OWNER_SUBKEY_COUNT, members)
            .map_err(|e| anyhow::anyhow!("failed to create SMPL schema: {e}"))?;

        let key = store::create_record_with_keypair(schema, ctx.keypair.clone()).await?;

        // Persist the created key into the op so retries are idempotent.
        let mut updated_op = op.clone();
        updated_op.payload = Bytes::copy_from_slice(key.to_string().as_bytes());
        if let Err(e) = pending_ops::update_op(updated_op).await {
            report_nonfatal(
                "chat.record",
                "Failed to persist DHT key into ConvRecordCreate op payload",
                e,
            );
        }

        // Close the freshly created record — with_record below will re-open it.
        if let Err(e) = store::close_record(key.clone()).await {
            warn!("Failed to close newly created SMPL record: {e}");
        }

        key
    } else {
        let key_str = std::str::from_utf8(&op.payload)
            .context("ConvRecordCreate op payload is not valid UTF-8")?;
        parse_record_key(key_str)
            .map_err(|e| anyhow::anyhow!("ConvRecordCreate op payload is not a valid key: {e}"))?
    };

    // Write manifest, roster, key ring, and initial feed meta to DHT.
    let manifest_bytes = reconcile_to_automerge(None, &conv.manifest)?;
    let roster_bytes = reconcile_to_automerge(None, &conv.roster)?;
    let key_ring_bytes = reconcile_to_automerge(None, &conv.key_ring)?;
    let feed_meta = ParticipantFeedMeta::default();
    let feed_meta_bytes = reconcile_to_automerge(None, &feed_meta)?;
    let feed_subkey = member_feed_subkey(0);

    let final_key = manifest_key.to_string();
    sync_manager::with_record(manifest_key, Some(ctx.keypair.clone()), |key| {
        let manifest_bytes = manifest_bytes.clone();
        let roster_bytes = roster_bytes.clone();
        let key_ring_bytes = key_ring_bytes.clone();
        let feed_meta_bytes = feed_meta_bytes.clone();
        let conv_key = conv_key.clone();
        async move {
            store::store(
                &key,
                ConversationManifest::SUBKEY,
                &manifest_bytes,
                &conv_key,
            )
            .await?;
            store::store(&key, ConversationRoster::SUBKEY, &roster_bytes, &conv_key).await?;
            store::store_unencrypted(&key, ConversationKeyRing::SUBKEY, key_ring_bytes).await?;
            store::store(&key, feed_subkey, &feed_meta_bytes, &conv_key).await
        }
    })
    .await?;

    // Save conversation locally under the final DHT key.
    super::storage::save_for_account(account_id, &final_key, &conv).await?;

    // Best-effort delete the provisional local row.
    if let Err(e) = super::storage::delete_for_account(account_id, provisional_key).await {
        warn!("Failed to delete provisional conversation row {provisional_key}: {e}");
    }

    Ok(final_key)
}

/// Loads the manifest from a conversation DHT record.
pub async fn load_manifest(
    manifest_key: RecordKey,
    secret: &SharedSecret,
) -> Result<ConversationManifest> {
    let bytes = sync_manager::read_subkey(
        manifest_key,
        ConversationManifest::SUBKEY,
        secret,
        CompressionDomain::Structured,
    )
    .await?;
    Ok(crate::helpers::sync::automerge::from_automerge(&bytes)?)
}

/// Loads the roster from a conversation DHT record.
pub async fn load_roster(
    manifest_key: RecordKey,
    secret: &SharedSecret,
) -> Result<ConversationRoster> {
    let bytes = sync_manager::read_subkey(
        manifest_key,
        ConversationRoster::SUBKEY,
        secret,
        CompressionDomain::Structured,
    )
    .await?;
    Ok(crate::helpers::sync::automerge::from_automerge(&bytes)?)
}

// ── Conversation sync functions ─────────────────────────────────────────

/// Maximum automerge payload size before compression+encryption.
/// Veilid DHT subkey limit = 32768 bytes. Compression+encryption add overhead
/// (~44 bytes AEAD, ~8 bytes version header, ~200-500 bytes automerge framing).
/// Use 24000 bytes as a conservative pre-compression threshold (~75% of limit).
const PAGE_SIZE_THRESHOLD: usize = 24_000;

/// Maximum data subkeys in an archive DFLT(16) record (subkey 0 = index).
const ARCHIVE_MAX_PAGES: u32 = 15;

/// Checks whether the head page exceeds the size threshold.
fn page_exceeds_threshold(page: &super::models::feed::MessagePage) -> bool {
    reconcile_to_automerge(None, page).is_ok_and(|enc| enc.len() > PAGE_SIZE_THRESHOLD)
}

/// Result of a page rotation: the frozen archive page and the new head page.
struct RotationResult {
    /// The frozen page to write to the archive DFLT record.
    archive_page: super::models::feed::MessagePage,
    /// Fresh head page containing only messages that overflowed.
    new_head: super::models::feed::MessagePage,
}

/// Splits the head page into an archive page (all but the last message) and a
/// fresh head page (only the last message). Returns `None` if the page doesn't
/// need rotation (fits within threshold or has ≤1 message).
fn split_for_rotation(
    page: &super::models::feed::MessagePage,
) -> Option<RotationResult> {
    if page.messages.len() <= 1 || !page_exceeds_threshold(page) {
        return None;
    }

    // Archive = all messages except the last one. The last message starts the
    // new head page so it is included in the next DHT write.
    let split_point = page.messages.len() - 1;
    let archive_msgs = page.messages[..split_point].to_vec();
    let head_msgs = page.messages[split_point..].to_vec();

    let archive_page = super::models::feed::MessagePage {
        messages: archive_msgs.clone(),
        page_seq_start: archive_msgs.first().map_or(0, |m| m.seq),
        page_seq_end: archive_msgs.last().map_or(0, |m| m.seq),
    };

    let new_head = super::models::feed::MessagePage {
        messages: head_msgs.clone(),
        page_seq_start: head_msgs.first().map_or(0, |m| m.seq),
        page_seq_end: head_msgs.last().map_or(0, |m| m.seq),
    };

    Some(RotationResult {
        archive_page,
        new_head,
    })
}

/// Creates or reuses a DFLT(16) archive record for the member, writes the
/// frozen page to the next available subkey, updates the `ArchiveIndex` in
/// subkey 0, and returns the updated feed meta.
///
/// When the current archive is full (15 pages), a new DFLT is created and
/// chained via `ArchiveIndex.next_archive_key`.
#[allow(clippy::cast_possible_truncation)]
async fn write_archive_page(
    archive_page: &super::models::feed::MessagePage,
    feed_meta: &mut ParticipantFeedMeta,
    conv_secret: &SharedSecret,
    keypair: &veilid_core::KeyPair,
) -> Result<()> {
    let archive_key = if feed_meta.archive_key.is_empty() {
        // First overflow — create initial archive DFLT(16).
        let schema = DHTSchema::dflt(16)
            .map_err(|e| anyhow::anyhow!("failed to create archive DFLT schema: {e}"))?;
        let key = store::create_record_with_keypair(schema, keypair.clone()).await?;
        if let Err(e) = store::close_record(key.clone()).await {
            warn!("Failed to close newly created archive record: {e}");
        }
        let key_str = key.to_string();
        feed_meta.archive_key.clone_from(&key_str);
        info!("Created archive DFLT record: {key_str}");
        key
    } else {
        parse_record_key(&feed_meta.archive_key)
            .map_err(|e| anyhow::anyhow!("invalid archive_key in feed_meta: {e}"))?
    };

    // Load current archive index (or default for fresh record).
    let (mut index, target_key) = sync_manager::with_record(
        archive_key.clone(),
        Some(keypair.clone()),
        |key| async move {
            let index_bytes = store::load_opt(
                &key,
                0,
                conv_secret,
                false,
                CompressionDomain::Structured,
            )
            .await?;
            let index: ArchiveIndex = index_bytes
                .and_then(|b| from_automerge::<ArchiveIndex>(&b).ok())
                .unwrap_or_default();
            Ok((index, key))
        },
    )
    .await?;

    // Check if current archive is full — chain to new DFLT.
    if index.page_count >= ARCHIVE_MAX_PAGES {
        if let Err(e) = store::close_record(target_key).await {
            warn!("Failed to close full archive record: {e}");
        }
        let schema = DHTSchema::dflt(16)
            .map_err(|e| anyhow::anyhow!("failed to create chained archive DFLT: {e}"))?;
        let new_key = store::create_record_with_keypair(schema, keypair.clone()).await?;
        if let Err(e) = store::close_record(new_key.clone()).await {
            warn!("Failed to close newly chained archive record: {e}");
        }
        let new_key_str = new_key.to_string();
        // Update the old archive's index to point to the new one.
        index.next_archive_key = new_key_str.clone();
        sync_manager::with_record(
            archive_key,
            Some(keypair.clone()),
            |key| {
                let secret = conv_secret.clone();
                let idx = index.clone();
                async move {
                    store::reconcile_write_open(&key, 0, &secret, false, &idx).await?;
                    Ok(())
                }
            },
        )
        .await?;
        // Reset for the new archive.
        feed_meta.archive_key = new_key_str;
        index = ArchiveIndex::default();
        info!("Chained to new archive DFLT record: {}", feed_meta.archive_key);
    }

    // Write the frozen page to the next available subkey (1-based).
    let page_subkey = index.page_count + 1;
    let page_bytes = reconcile_to_automerge(None, archive_page)?;
    let final_archive_key = parse_record_key(&feed_meta.archive_key)
        .map_err(|e| anyhow::anyhow!("invalid archive_key after chain: {e}"))?;

    sync_manager::with_record(
        final_archive_key,
        Some(keypair.clone()),
        |key| {
            let secret = conv_secret.clone();
            let page_bytes = page_bytes.clone();
            let seq_start = archive_page.page_seq_start;
            let seq_end = archive_page.page_seq_end;
            let mut idx = index;
            async move {
                store::store(&key, page_subkey, &page_bytes, &secret).await?;
                // Update index.
                idx.page_count += 1;
                idx.seq_ranges.push(SeqRange {
                    start: seq_start,
                    end: seq_end,
                });
                store::reconcile_write_open(&key, 0, &secret, false, &idx).await?;
                Ok(())
            }
        },
    )
    .await?;

    feed_meta.archive_page_count += 1;
    Ok(())
}

/// Sync feed meta + head page to the conversation SMPL record.
///
/// When the head page exceeds `PAGE_SIZE_THRESHOLD`, performs archive rotation:
/// freezes the current head into an archive DFLT record, updates feed meta
/// with the archive key, and writes a fresh head page to the SMPL subkey.
pub async fn sync_conv_feed(op: &PendingOperation, ctx: &IdentityContext) -> Result<()> {
    let my_identity_key = ctx.user.dht_key();
    let my_username = ctx.user.username();
    let target_key_str = op
        .target_key
        .as_deref()
        .context("ConvFeedSync op missing target_key")?
        .to_owned();
    let account_id = ctx.user.account_id().to_owned();

    with_conv_sync_ctx(
        op,
        "ConvFeedSync op missing target_key",
        ctx,
        move |c, keypair| async move {
            let member_index = c
                .conv
                .roster
                .members
                .iter()
                .position(|m| m.identity_key == my_identity_key)
                .context("Not in roster")?;
            let feed_subkey = member_feed_subkey(member_index);
            // Build head page from only messages at or after head_page_start_seq.
            // This prevents re-archiving messages already written to archive DFLT.
            let head_start = c.conv.my_feed_meta.head_page_start_seq;
            let full_page = {
                let my_msgs: Vec<_> = c
                    .conv
                    .messages
                    .iter()
                    .filter(|m| m.sender_username == my_username && m.seq >= head_start)
                    .cloned()
                    .collect();
                let end = my_msgs.last().map_or(0, |m| m.seq);
                super::models::feed::MessagePage {
                    messages: my_msgs,
                    page_seq_start: head_start,
                    page_seq_end: end,
                }
            };

            // Check for overflow → archive rotation.
            let (page, feed_meta) = if let Some(rotation) = split_for_rotation(&full_page) {
                info!(
                    "Page rotation: archiving {} msgs, new head has {} msgs",
                    rotation.archive_page.messages.len(),
                    rotation.new_head.messages.len()
                );
                let mut meta = c.conv.my_feed_meta.clone();
                write_archive_page(
                    &rotation.archive_page,
                    &mut meta,
                    &c.secret,
                    &keypair,
                )
                .await?;
                meta.head_page_start_seq = rotation.new_head.page_seq_start;

                // Persist updated feed meta locally so subsequent syncs see the
                // archive_key even if this op is retried.
                let mut updated_conv = c.conv.clone();
                updated_conv.my_feed_meta = meta.clone();
                if let Err(e) =
                    super::storage::save_for_account(&account_id, &target_key_str, &updated_conv)
                        .await
                {
                    report_nonfatal(
                        "chat.record",
                        "Failed to persist feed meta after rotation",
                        e,
                    );
                }

                (rotation.new_head, meta)
            } else {
                (full_page, c.conv.my_feed_meta.clone())
            };

            // Write feed meta + head page to SMPL record.
            sync_manager::with_record(c.record_key, Some(keypair), |key| {
                let secret = c.secret.clone();
                async move {
                    store::reconcile_write_open(
                        &key,
                        feed_subkey,
                        &secret,
                        false,
                        &feed_meta,
                    )
                    .await?;
                    store::reconcile_write_open(
                        &key,
                        member_page_subkey(member_index),
                        &secret,
                        false,
                        &page,
                    )
                    .await?;
                    Ok(())
                }
            })
            .await
        },
    )
    .await
}

/// Generic sync for encrypted owner subkeys that implement `ConvSubkey`.
async fn sync_conv_owner_subkey<T: ConvSubkey>(
    op: &PendingOperation,
    ctx: &IdentityContext,
    label: &'static str,
    extract: fn(&super::storage::LocalConversation) -> &T,
) -> Result<()> {
    with_conv_sync_ctx(op, label, ctx, |c, keypair| async move {
        sync_manager::with_record(c.record_key, Some(keypair), |key| async move {
            store::reconcile_write_open(&key, T::SUBKEY, &c.secret, false, extract(&c.conv))
                .await?;
            Ok(())
        })
        .await
    })
    .await
}

/// Sync manifest to the conversation DHT record.
pub async fn sync_conv_manifest(op: &PendingOperation, ctx: &IdentityContext) -> Result<()> {
    sync_conv_owner_subkey(op, ctx, "ConvManifestSync op missing target_key", |c| {
        &c.manifest
    })
    .await
}

/// Sync roster to the conversation DHT record.
pub async fn sync_conv_roster(op: &PendingOperation, ctx: &IdentityContext) -> Result<()> {
    sync_conv_owner_subkey(op, ctx, "ConvRosterSync op missing target_key", |c| {
        &c.roster
    })
    .await
}

/// Sync key ring to the conversation DHT record (subkey 2, unencrypted).
pub async fn sync_conv_key_ring(op: &PendingOperation, ctx: &IdentityContext) -> Result<()> {
    let (record_key, conv) =
        conv_target_and_local(op, "ConvKeyRingSync op missing target_key", ctx).await?;

    sync_manager::with_record(record_key, Some(ctx.keypair.clone()), |key| {
        let key_ring = conv.key_ring;
        async move {
            let existing = store::load_unencrypted(&key, ConversationKeyRing::SUBKEY, false)
                .await?
                .unwrap_or_default();
            let existing_ref = if existing.is_empty() {
                None
            } else {
                Some(existing.as_slice())
            };
            let key_ring_bytes = reconcile_to_automerge(existing_ref, &key_ring)?;
            store::store_unencrypted(&key, ConversationKeyRing::SUBKEY, key_ring_bytes).await
        }
    })
    .await
}

// ── Cold-start conversation hydration ───────────────────────────────────

/// Pulls a single conversation's full state from DHT (key ring, manifest,
/// roster, all member head pages) and saves it locally.
///
/// Used during new-device pairing and lazy on-open recovery. Failures on
/// individual conversations are non-fatal and logged.
#[allow(clippy::too_many_lines)]
pub async fn hydrate_conversation(
    manifest_key: RecordKey,
    manifest_key_str: &str,
    account_id: &str,
    my_identity_key: &str,
    keypair: &veilid_core::KeyPair,
) -> Result<super::storage::LocalConversation> {
    // 1. Load key ring (unencrypted) and unwrap conversation key
    let key_ring_bytes = sync_manager::with_record(manifest_key.clone(), None, |key| async move {
        store::load_unencrypted(&key, ConversationKeyRing::SUBKEY, true)
            .await?
            .context("Key ring subkey empty")
    })
    .await?;
    let key_ring: ConversationKeyRing = from_automerge(&key_ring_bytes)?;
    let entry = key_ring
        .find_entry(my_identity_key)
        .context("Not in key ring")?;
    let secret =
        unwrap_conversation_key(&entry.wrapped_key, keypair, &key_ring.owner_identity_key).await?;

    // 2. Load manifest + roster + all member head pages + all feed metas
    #[allow(clippy::type_complexity)]
    let (manifest_bytes, roster, pages, feed_metas, my_feed_meta): (
        Vec<u8>,
        ConversationRoster,
        Vec<Option<Vec<u8>>>,
        Vec<Option<ParticipantFeedMeta>>,
        Option<ParticipantFeedMeta>,
    ) = sync_manager::with_record(manifest_key, None, |key| {
        let secret = secret.clone();
        async move {
            let manifest_bytes = store::load_opt(
                &key,
                ConversationManifest::SUBKEY,
                &secret,
                true,
                CompressionDomain::Structured,
            )
            .await?
            .context("Manifest subkey empty")?;
            let roster_bytes = store::load_opt(
                &key,
                ConversationRoster::SUBKEY,
                &secret,
                true,
                CompressionDomain::Structured,
            )
            .await?
            .context("Roster subkey empty")?;
            let roster: ConversationRoster = from_automerge(&roster_bytes)?;
            let member_count = roster.members.len();
            let mut pages = Vec::with_capacity(member_count);
            let mut feed_metas = Vec::with_capacity(member_count);
            for i in 0..member_count {
                pages.push(
                    store::load_opt(
                        &key,
                        member_page_subkey(i),
                        &secret,
                        true,
                        CompressionDomain::Structured,
                    )
                    .await?,
                );
                feed_metas.push(
                    store::load_opt(
                        &key,
                        member_feed_subkey(i),
                        &secret,
                        true,
                        CompressionDomain::Structured,
                    )
                    .await?
                    .and_then(|b| from_automerge::<ParticipantFeedMeta>(&b).ok()),
                );
            }
            // My own feed meta for local state.
            let my_feed_meta = roster
                .members
                .iter()
                .position(|m| m.identity_key == my_identity_key)
                .and_then(|idx| feed_metas.get(idx).cloned().flatten());
            Ok((manifest_bytes, roster, pages, feed_metas, my_feed_meta))
        }
    })
    .await?;
    let manifest: ConversationManifest = from_automerge(&manifest_bytes)?;

    // 3. Collect head page messages.
    let mut all_messages = collect_sorted_messages(pages);

    // 4. Load archive pages for each member that has an archive_key.
    for meta in &feed_metas {
        let Some(meta) = meta else { continue };
        if meta.archive_key.is_empty() {
            continue;
        }
        match load_archive_chain(&meta.archive_key, &secret).await {
            Ok(archive_msgs) => all_messages.extend(archive_msgs),
            Err(e) => report_nonfatal(
                "chat.record",
                "Failed to load archive chain during hydration",
                e,
            ),
        }
    }
    // Re-sort after merging archive pages.
    all_messages.sort_by_key(|m| m.timestamp);

    // 5. Build and save LocalConversation
    let mut conv = super::storage::LocalConversation::with_conv_key(&secret);
    conv.manifest = manifest;
    conv.roster = roster;
    conv.key_ring = key_ring;
    conv.messages = all_messages;
    if let Some(meta) = my_feed_meta {
        conv.my_feed_meta = meta;
    }
    super::storage::save_for_account(account_id, manifest_key_str, &conv).await?;

    Ok(conv)
}

/// Safety bound to prevent infinite loops on corrupt chain pointers.
const MAX_ARCHIVE_CHAIN_DEPTH: usize = 64;

/// Loads all archive pages from a chain of DFLT records, following
/// `ArchiveIndex.next_archive_key` links. Returns all messages sorted by timestamp.
async fn load_archive_chain(
    first_archive_key: &str,
    secret: &SharedSecret,
) -> Result<Vec<super::models::feed::FeedMessage>> {
    let mut all_messages = Vec::new();
    let mut current_key_str = first_archive_key.to_owned();

    for _ in 0..MAX_ARCHIVE_CHAIN_DEPTH {
        if current_key_str.is_empty() {
            break;
        }
        let archive_key = parse_record_key(&current_key_str)
            .map_err(|e| anyhow::anyhow!("invalid archive chain key: {e}"))?;

        let (index, pages) = sync_manager::with_record(archive_key, None, |key| {
            let secret = secret.clone();
            async move {
                // Load index from subkey 0.
                let index: ArchiveIndex = store::load_opt(
                    &key,
                    0,
                    &secret,
                    true,
                    CompressionDomain::Structured,
                )
                .await?
                .and_then(|b| from_automerge::<ArchiveIndex>(&b).ok())
                .unwrap_or_default();

                // Load all data pages (subkeys 1..=page_count).
                let mut pages = Vec::with_capacity(index.page_count as usize);
                for subkey in 1..=index.page_count {
                    pages.push(
                        store::load_opt(
                            &key,
                            subkey,
                            &secret,
                            true,
                            CompressionDomain::Structured,
                        )
                        .await?,
                    );
                }
                Ok((index, pages))
            }
        })
        .await?;

        all_messages.extend(collect_sorted_messages(pages));
        current_key_str = index.next_archive_key;
    }

    Ok(all_messages)
}

/// Hydrates ALL conversations from the `ConversationIndex` — pulls every
/// conversation's key ring, manifest, roster, and message history from DHT.
///
/// Called during new-device pairing to ensure all data is cached locally
/// before the old device potentially goes offline. Individual conversation
/// failures are logged and skipped (non-fatal).
///
/// Returns the list of conversation record keys that failed to hydrate.
/// The caller should persist these for retry on network reconnect (D5 fix).
pub async fn hydrate_all_conversations(
    account_id: &str,
    my_identity_key: &str,
    keypair: &veilid_core::KeyPair,
) -> Vec<String> {
    const MAX_HYDRATE_CONCURRENCY: usize = 4;

    let Ok(index) = crate::helpers::sync::store_trait::load_local::<
        super::models::conversation::ConversationIndex,
    >(account_id.as_bytes())
    .await
    else {
        report_nonfatal(
            "chat.record",
            "Failed to load ConversationIndex for hydration",
            "load_local error",
        );
        return Vec::new();
    };

    let semaphore = Arc::new(Semaphore::new(MAX_HYDRATE_CONCURRENCY));
    let mut tasks = tokio::task::JoinSet::new();

    for entry in index.conversations.values() {
        let conversation_record_key = entry.conversation_record_key.clone();
        let contact_username = entry.contact_username.clone();
        let Ok(manifest_key) = parse_record_key(&conversation_record_key) else {
            report_nonfatal(
                "chat.record",
                "Invalid conversation key during hydration",
                &conversation_record_key,
            );
            continue;
        };
        let sem = Arc::clone(&semaphore);
        let account_id = account_id.to_owned();
        let my_identity_key = my_identity_key.to_owned();
        let keypair = keypair.clone();
        tasks.spawn(async move {
            let Ok(_permit) = sem.acquire_owned().await else {
                report_nonfatal(
                    "chat.record",
                    "Failed to acquire hydration permit",
                    &conversation_record_key,
                );
                return Some(conversation_record_key);
            };
            if let Err(e) = hydrate_conversation(
                manifest_key,
                &conversation_record_key,
                &account_id,
                &my_identity_key,
                &keypair,
            )
            .await
            {
                report_nonfatal(
                    "chat.record",
                    "Failed to hydrate conversation after pairing",
                    format!("{contact_username} ({conversation_record_key}): {e}"),
                );
                return Some(conversation_record_key);
            }
            None
        });
    }

    let mut failed = Vec::new();
    while let Some(result) = tasks.join_next().await {
        match result {
            Ok(Some(key)) => failed.push(key),
            Ok(None) => {}
            Err(e) => {
                report_nonfatal("chat.record", "Hydration task panicked", format!("{e}"));
            }
        }
    }
    failed
}

// ── Failed hydration tracking (D5 fix) ──────────────────────────────────

const FAILED_HYDRATION_TABLE: &str = "oo_failed_hydrations";

fn hydration_key(account_id: &str) -> Vec<u8> {
    format!("{account_id}:failed").into_bytes()
}

/// Persist the list of conversation keys that failed to hydrate.
pub async fn store_failed_hydrations(account_id: &str, keys: &[String]) -> Result<()> {
    let payload = keys.join("\n");
    crate::veilid::table_store::store(
        FAILED_HYDRATION_TABLE,
        1,
        0,
        &hydration_key(account_id),
        payload.as_bytes(),
    )
    .await
}

/// Load the list of conversation keys that previously failed to hydrate.
async fn load_failed_hydrations(account_id: &str) -> Result<Vec<String>> {
    let bytes = crate::veilid::table_store::load_opt(
        FAILED_HYDRATION_TABLE,
        1,
        0,
        &hydration_key(account_id),
    )
    .await?;
    let Some(bytes) = bytes else {
        return Ok(Vec::new());
    };
    let text = String::from_utf8(bytes).unwrap_or_default();
    Ok(text
        .lines()
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect())
}

/// Clear the failed hydration list for an account.
async fn clear_failed_hydrations(account_id: &str) -> Result<()> {
    crate::veilid::table_store::delete(
        FAILED_HYDRATION_TABLE,
        1,
        0,
        &hydration_key(account_id),
    )
    .await
}

/// Retry hydrating conversations that previously failed.
/// Called on network reconnect. Clears the list if all succeed.
pub async fn retry_failed_hydrations() {
    let Some(ctx) = crate::user::ctx::UserCtx::try_current() else {
        return;
    };
    let Some(ref kp) = ctx.keypair else { return };
    let account_id = ctx.account_id.as_ref();

    let keys = match load_failed_hydrations(account_id).await {
        Ok(k) if k.is_empty() => return,
        Ok(k) => k,
        Err(e) => {
            report_nonfatal("chat.record", "Failed to load failed hydrations", e);
            return;
        }
    };

    let dht_key_str = ctx.dht_key.as_ref();
    let mut still_failed = Vec::new();
    for key_str in &keys {
        let Ok(manifest_key) = parse_record_key(key_str) else {
            continue;
        };
        if hydrate_conversation(manifest_key, key_str, account_id, dht_key_str, kp)
            .await
            .is_err()
        {
            still_failed.push(key_str.clone());
        }
    }

    if still_failed.is_empty() {
        if let Err(e) = clear_failed_hydrations(account_id).await {
            report_nonfatal("chat.record", "Failed to clear hydration list", e);
        }
    } else if let Err(e) = store_failed_hydrations(account_id, &still_failed).await {
        report_nonfatal("chat.record", "Failed to update hydration list", e);
    }
}
