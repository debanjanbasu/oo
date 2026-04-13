//! Feed sync, archive rotation, and owner-subkey sync for conversation records.

use anyhow::{Context, Result};
use dioxus::logger::tracing::{debug, warn};
use veilid_core::{DHTSchema, RecordKey, SharedSecret};

use crate::{
    chat::{
        feed::{ArchiveIndex, ParticipantFeedMeta, SeqRange},
        manifest::{
            ConvSubkey, ConversationKeyRing, ConversationManifest, ConversationRoster,
        },
    },
    compression::codec::CompressionDomain,
    config,
    storage::{
        automerge::{from_automerge, reconcile_to_automerge},
        background_errors::report_nonfatal,
    },
    models::pending_operation::PendingOperation,
    user::identity_context::IdentityContext,
    veilid::core::parse_record_key,
    veilid::{store, sync_manager},
};

use super::{member_feed_subkey, member_page_subkey};
use super::sync_ctx::{conv_target_and_local, with_conv_sync_ctx};

/// Checks whether the head page exceeds the size threshold.
fn page_exceeds_threshold(page: &super::super::models::feed::MessagePage) -> bool {
    reconcile_to_automerge(None, page)
        .is_ok_and(|enc| enc.len() > config::chat::PAGE_SIZE_THRESHOLD)
}

/// Result of a page rotation: the frozen archive page and the new head page.
struct RotationResult {
    /// The frozen page to write to the archive DFLT record.
    archive_page: super::super::models::feed::MessagePage,
    /// Fresh head page containing only messages that overflowed.
    new_head: super::super::models::feed::MessagePage,
}

/// Splits the head page into an archive page (all but the last message) and a
/// fresh head page (only the last message). Returns `None` if the page doesn't
/// need rotation (fits within threshold or has ≤1 message).
fn split_for_rotation(
    page: &super::super::models::feed::MessagePage,
) -> Option<RotationResult> {
    if page.messages.len() <= 1 || !page_exceeds_threshold(page) {
        return None;
    }

    // Archive = all messages except the last one. The last message starts the
    // new head page so it is included in the next DHT write.
    let split_point = page.messages.len() - 1;
    let archive_msgs = page.messages[..split_point].to_vec();
    let head_msgs = page.messages[split_point..].to_vec();

    let arch_seq_start = archive_msgs.first().map_or(0, |m| m.seq);
    let arch_seq_end = archive_msgs.last().map_or(0, |m| m.seq);
    let head_seq_start = head_msgs.first().map_or(0, |m| m.seq);
    let head_seq_end = head_msgs.last().map_or(0, |m| m.seq);

    let archive_page = super::super::models::feed::MessagePage {
        messages: archive_msgs,
        page_seq_start: arch_seq_start,
        page_seq_end: arch_seq_end,
    };

    let new_head = super::super::models::feed::MessagePage {
        messages: head_msgs,
        page_seq_start: head_seq_start,
        page_seq_end: head_seq_end,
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
// SAFETY: Archive page indices and subkey counts are bounded by DFLT(16) schema limits; well under u32::MAX.
#[allow(clippy::cast_possible_truncation, clippy::too_many_lines)]
async fn write_archive_page(
    archive_page: &super::super::models::feed::MessagePage,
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
        debug!("Created archive DFLT record: {key_str}");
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
            let index: ArchiveIndex =
                index_bytes.map_or_else(ArchiveIndex::default, |b| {
                    from_automerge::<ArchiveIndex>(&b).unwrap_or_else(|e| {
                        report_nonfatal(
                            "chat.record",
                            "Corrupt ArchiveIndex in write_archive_page, using default",
                            e,
                        );
                        ArchiveIndex::default()
                    })
                });
            Ok((index, key))
        },
    )
    .await?;

    // Check if current archive is full — chain to new DFLT.
    if index.page_count >= config::chat::ARCHIVE_MAX_PAGES {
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
        debug!("Chained to new archive DFLT record: {}", feed_meta.archive_key);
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
                super::super::models::feed::MessagePage {
                    messages: my_msgs,
                    page_seq_start: head_start,
                    page_seq_end: end,
                }
            };

            // Check for overflow → archive rotation.
            let (page, feed_meta) = if let Some(rotation) = split_for_rotation(&full_page) {
                debug!(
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
                    super::super::storage::save_for_account(&account_id, &target_key_str, &updated_conv)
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
    extract: fn(&super::super::storage::LocalConversation) -> &T,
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
    Ok(crate::storage::automerge::from_automerge(&bytes)?)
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
    Ok(crate::storage::automerge::from_automerge(&bytes)?)
}
