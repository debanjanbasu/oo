//! Feed sync, archive rotation, and owner-subkey sync for conversation records.

use anyhow::{Context, Result};
use dioxus::logger::tracing::warn;
use veilid_core::{DHTSchema, RecordKey, SharedSecret};

use crate::{
    chat::{
        feed::{ArchiveIndex, MessagePage, ParticipantFeedMeta, SeqRange, message_seq_bounds},
        manifest::{ConvSubkey, ConversationKeyRing, ConversationRoster},
    },
    compression::codec::CompressionDomain,
    config,
    models::pending_operation::PendingOperation,
    storage::{
        automerge::{from_automerge, reconcile_to_automerge},
        background_errors::report_nonfatal,
    },
    user::identity_context::IdentityContext,
    veilid::{core::parse_record_key, store, sync_manager, table_store},
};

use super::sync_ctx::{conv_target_and_local, with_conv_sync_ctx};
use super::{member_feed_subkey, member_page_subkey};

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
fn split_for_rotation(page: &super::super::models::feed::MessagePage) -> Option<RotationResult> {
    if page.messages.len() <= 1 || !page_exceeds_threshold(page) {
        return None;
    }

    // Archive = all messages except the last one. The last message starts the
    // new head page so it is included in the next DHT write.
    let split_point = page.messages.len() - 1;
    let archive_msgs = page.messages[..split_point].to_vec();
    let head_msgs = page.messages[split_point..].to_vec();

    let (arch_seq_start, arch_seq_end) = message_seq_bounds(&archive_msgs);
    let (head_seq_start, head_seq_end) = message_seq_bounds(&head_msgs);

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

const PENDING_ARCHIVE_TABLE: &str = "oo_pending_archives";

fn pending_archive_key(account_id: &str, manifest_key_str: &str, member_index: usize) -> Vec<u8> {
    format!("{account_id}\0{manifest_key_str}\0{member_index}").into_bytes()
}

async fn load_pending_archive_key(
    account_id: &str,
    manifest_key_str: &str,
    member_index: usize,
) -> Result<Option<RecordKey>> {
    let Some(bytes) = table_store::load_opt(
        PENDING_ARCHIVE_TABLE,
        1,
        0,
        &pending_archive_key(account_id, manifest_key_str, member_index),
    )
    .await?
    else {
        return Ok(None);
    };
    let key = String::from_utf8(bytes)
        .map_err(|e| anyhow::anyhow!("invalid UTF-8 in staged archive key: {e}"))?;
    Ok(Some(parse_record_key(&key).map_err(|e| {
        anyhow::anyhow!("invalid staged archive key: {e}")
    })?))
}

async fn store_pending_archive_key(
    account_id: &str,
    manifest_key_str: &str,
    member_index: usize,
    key: &RecordKey,
) -> Result<()> {
    let key_str = key.to_string();
    table_store::store(
        PENDING_ARCHIVE_TABLE,
        1,
        0,
        &pending_archive_key(account_id, manifest_key_str, member_index),
        key_str.as_bytes(),
    )
    .await
}

async fn clear_pending_archive_key(
    account_id: &str,
    manifest_key_str: &str,
    member_index: usize,
) -> Result<()> {
    table_store::delete(
        PENDING_ARCHIVE_TABLE,
        1,
        0,
        &pending_archive_key(account_id, manifest_key_str, member_index),
    )
    .await
}

async fn create_archive_record(keypair: &veilid_core::KeyPair) -> Result<RecordKey> {
    let schema = DHTSchema::dflt(16)
        .map_err(|e| anyhow::anyhow!("failed to create archive DFLT schema: {e}"))?;
    let key = store::create_record_with_keypair(schema, keypair.clone()).await?;
    if let Err(e) = store::close_record(key.clone()).await {
        warn!("Failed to close newly created archive record: {e}");
    }
    Ok(key)
}

fn archive_page_already_written(index: &ArchiveIndex, archive_page: &MessagePage) -> bool {
    index.seq_ranges.last().is_some_and(|range| {
        range.start == archive_page.page_seq_start && range.end == archive_page.page_seq_end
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
    archive_page: &MessagePage,
    feed_meta: &mut ParticipantFeedMeta,
    conv_secret: &SharedSecret,
    keypair: &veilid_core::KeyPair,
    account_id: &str,
    manifest_key_str: &str,
    member_index: usize,
) -> Result<()> {
    let had_published_archive = !feed_meta.archive_key.is_empty();
    let staged_archive_key = if had_published_archive {
        None
    } else {
        load_pending_archive_key(account_id, manifest_key_str, member_index).await?
    };
    let mut current_archive_key = if let Some(staged_archive_key) = staged_archive_key.clone() {
        staged_archive_key
    } else if had_published_archive {
        parse_record_key(&feed_meta.archive_key)
            .map_err(|e| anyhow::anyhow!("invalid archive_key in feed_meta: {e}"))?
    } else {
        let key = create_archive_record(keypair).await?;
        store_pending_archive_key(account_id, manifest_key_str, member_index, &key).await?;
        key
    };

    // Load current archive index (or default for fresh record).
    let mut index = sync_manager::with_record(
        current_archive_key.clone(),
        Some(keypair.clone()),
        |key| async move {
            let index_bytes =
                store::load_opt(&key, 0, conv_secret, false, CompressionDomain::Structured).await?;
            let index: ArchiveIndex = index_bytes.map_or_else(ArchiveIndex::default, |b| {
                from_automerge::<ArchiveIndex>(&b).unwrap_or_else(|e| {
                    report_nonfatal(
                        "chat.record",
                        "Corrupt ArchiveIndex in write_archive_page, using default",
                        e,
                    );
                    ArchiveIndex::default()
                })
            });
            Ok(index)
        },
    )
    .await?;

    if !had_published_archive && archive_page_already_written(&index, archive_page) {
        feed_meta.archive_key = current_archive_key.to_string();
        feed_meta.archive_page_count = feed_meta.archive_page_count.max(index.page_count);
        if let Err(e) = clear_pending_archive_key(account_id, manifest_key_str, member_index).await
        {
            report_nonfatal(
                "chat.record",
                "Failed to clear staged archive key after reuse",
                e,
            );
        }
        return Ok(());
    }

    let mut final_archive_key_str = current_archive_key.to_string();

    // Check if current archive is full — chain to the next DFLT, reusing an
    // already-published next link on retries instead of minting another record.
    if index.page_count >= config::chat::ARCHIVE_MAX_PAGES {
        let next_archive_key = if index.next_archive_key.is_empty() {
            let new_key = create_archive_record(keypair).await?;
            index.next_archive_key = new_key.to_string();
            sync_manager::with_record(current_archive_key.clone(), Some(keypair.clone()), |key| {
                let idx = index.clone();
                let secret = conv_secret.clone();
                async move {
                    store::reconcile_write_open(&key, 0, &secret, false, &idx).await?;
                    Ok(())
                }
            })
            .await?;
            new_key
        } else {
            parse_record_key(&index.next_archive_key)
                .map_err(|e| anyhow::anyhow!("invalid chained archive key: {e}"))?
        };
        final_archive_key_str = next_archive_key.to_string();
        current_archive_key = next_archive_key;
        let loaded_index = sync_manager::with_record(
            current_archive_key.clone(),
            Some(keypair.clone()),
            |key| async move {
                let index_bytes =
                    store::load_opt(&key, 0, conv_secret, false, CompressionDomain::Structured)
                        .await?;
                let index = index_bytes.map_or_else(ArchiveIndex::default, |b| {
                    from_automerge::<ArchiveIndex>(&b).unwrap_or_else(|e| {
                        report_nonfatal(
                            "chat.record",
                            "Corrupt chained ArchiveIndex in write_archive_page, using default",
                            e,
                        );
                        ArchiveIndex::default()
                    })
                });
                Ok(index)
            },
        )
        .await?;
        if archive_page_already_written(&loaded_index, archive_page) {
            feed_meta.archive_key = final_archive_key_str;
            feed_meta.archive_page_count = feed_meta.archive_page_count.saturating_add(1);
            return Ok(());
        }
        index = loaded_index;
    }

    // Write the frozen page to the next available subkey (1-based).
    let page_subkey = index.page_count + 1;
    let page_bytes = reconcile_to_automerge(None, archive_page)?;

    sync_manager::with_record(current_archive_key, Some(keypair.clone()), |key| {
        let secret = conv_secret.clone();
        let page_bytes = page_bytes.clone();
        let seq_start = archive_page.page_seq_start;
        let seq_end = archive_page.page_seq_end;
        let mut idx = index;
        async move {
            store::store(&key, page_subkey, &page_bytes, &secret).await?;
            idx.page_count += 1;
            idx.seq_ranges.push(SeqRange {
                start: seq_start,
                end: seq_end,
            });
            store::reconcile_write_open(&key, 0, &secret, false, &idx).await?;
            Ok(())
        }
    })
    .await?;

    feed_meta.archive_key = final_archive_key_str;
    feed_meta.archive_page_count = feed_meta.archive_page_count.saturating_add(1);
    if !had_published_archive
        && let Err(e) = clear_pending_archive_key(account_id, manifest_key_str, member_index).await
    {
        report_nonfatal(
            "chat.record",
            "Failed to clear staged archive key after first archive write",
            e,
        );
    }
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
            let record_key = c.record_key;
            let secret = c.secret;
            let mut conv = c.conv;

            // Build head page from only messages at or after head_page_start_seq.
            // This prevents re-archiving messages already written to archive DFLT.
            let head_start = conv.my_feed_meta.head_page_start_seq;
            let full_page = {
                let my_msgs: Vec<_> = conv
                    .messages
                    .iter()
                    .filter(|m| m.sender_username == my_username && m.seq >= head_start)
                    .cloned()
                    .collect();
                let (_, page_seq_end) = message_seq_bounds(&my_msgs);
                MessagePage {
                    messages: my_msgs,
                    page_seq_start: head_start,
                    page_seq_end,
                }
            };

            // Check for overflow → archive rotation.
            let (page, feed_meta) = if let Some(rotation) = split_for_rotation(&full_page) {
                let mut meta = conv.my_feed_meta.clone();
                write_archive_page(
                    &rotation.archive_page,
                    &mut meta,
                    &secret,
                    &keypair,
                    &account_id,
                    &target_key_str,
                    member_index,
                )
                .await?;
                meta.head_page_start_seq = rotation.new_head.page_seq_start;

                // Persist updated feed meta locally so subsequent syncs see the
                // archive_key even if this op is retried.
                conv.my_feed_meta = meta.clone();
                if let Err(e) =
                    super::super::storage::save_for_account(&account_id, &target_key_str, conv)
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
                (full_page, conv.my_feed_meta.clone())
            };

            // Write feed meta + head page to SMPL record.
            sync_manager::with_record(record_key, Some(keypair), |key| {
                let secret = secret.clone();
                async move {
                    store::reconcile_write_open(&key, feed_subkey, &secret, false, &feed_meta)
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
