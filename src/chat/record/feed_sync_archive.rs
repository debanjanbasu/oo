use anyhow::Result;
use dioxus::logger::tracing::warn;
use veilid_core::{DHTSchema, KeyPair, RecordKey, SharedSecret};

use crate::{
    chat::feed::{ArchiveIndex, MessagePage, ParticipantFeedMeta, SeqRange, message_seq_bounds},
    compression::codec::CompressionDomain,
    config,
    storage::{
        automerge::{from_automerge, reconcile_to_automerge},
        background_errors::report_nonfatal,
    },
    veilid::{core::parse_record_key, store, sync_manager, table_store},
};

/// Result of a page rotation: the frozen archive page and the new head page.
pub(super) struct RotationResult {
    /// The frozen page to write to the archive DFLT record.
    pub(super) archive_page: MessagePage,
    /// Fresh head page containing only messages that overflowed.
    pub(super) new_head: MessagePage,
}

/// Splits the head page into an archive page (all but the last message) and a
/// fresh head page (only the last message). Returns `None` if the page doesn't
/// need rotation (fits within threshold or has ≤1 message).
pub(super) fn split_for_rotation(page: &MessagePage) -> Option<RotationResult> {
    if page.messages.len() <= 1
        || !reconcile_to_automerge(None, page)
            .is_ok_and(|enc| enc.len() > config::chat::PAGE_SIZE_THRESHOLD)
    {
        return None;
    }

    // Archive = all messages except the last one. The last message starts the
    // new head page so it is included in the next DHT write.
    let split_point = page.messages.len() - 1;
    let archive_msgs = page.messages[..split_point].to_vec();
    let head_msgs = page.messages[split_point..].to_vec();

    let (arch_seq_start, arch_seq_end) = message_seq_bounds(&archive_msgs);
    let (head_seq_start, head_seq_end) = message_seq_bounds(&head_msgs);

    let archive_page = MessagePage {
        messages: archive_msgs,
        page_seq_start: arch_seq_start,
        page_seq_end: arch_seq_end,
    };

    let new_head = MessagePage {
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

async fn create_archive_record(keypair: &KeyPair) -> Result<RecordKey> {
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
#[allow(clippy::cast_possible_truncation, clippy::too_many_lines)]
pub(super) async fn write_archive_page(
    archive_page: &MessagePage,
    feed_meta: &mut ParticipantFeedMeta,
    conv_secret: &SharedSecret,
    keypair: &KeyPair,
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
