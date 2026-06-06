use std::{mem, sync::Arc};

use anyhow::{Context, Result, bail};
use tokio::sync::Semaphore;
use veilid_core::{KeyPair, SharedSecret};

use crate::{
    chat::{
        conversation,
        feed::{ArchiveIndex, FeedMessage, ParticipantFeedMeta},
        local_store::{self, LocalConversation},
    },
    compression::codec::CompressionDomain,
    config,
    helpers::{bounded_concurrency::map_bounded_with_semaphore, store_lock::lock_store},
    session::epoch as session,
    storage::{automerge::from_automerge, background_errors::report_nonfatal},
    veilid::core::parse_record_key,
    veilid::{store, sync_manager},
};

use super::hydration::{collect_messages, merge_messages};

type HydrationBudget = Arc<Semaphore>;

fn session_stale(guard: Option<&session::SessionGuard>) -> bool {
    guard.is_some_and(|guard| !guard.is_current())
}

pub(super) async fn load_archive_messages(
    manifest_key_str: &str,
    feed_metas: &[Option<ParticipantFeedMeta>],
    secret: &SharedSecret,
    budget: &HydrationBudget,
    guard: Option<&session::SessionGuard>,
) -> Result<Vec<FeedMessage>> {
    if session_stale(guard) {
        bail!("session changed during archive hydration");
    }

    let archive_targets: Vec<_> = feed_metas
        .iter()
        .enumerate()
        .filter_map(|(member_index, feed_meta)| {
            feed_meta
                .as_ref()
                .filter(|feed_meta| !feed_meta.archive_key.is_empty())
                .map(|feed_meta| (member_index, feed_meta.archive_key.clone()))
        })
        .collect();
    let mut archive_messages = Vec::new();
    let mut loaded_archives = Vec::new();
    let (results, dropped) = map_bounded_with_semaphore(archive_targets, Arc::clone(budget), {
        let secret = secret.clone();
        move |(member_index, archive_key)| {
            let secret = secret.clone();
            async move {
                let result = load_archive_chain(&archive_key, &secret).await;
                (member_index, archive_key, result)
            }
        }
    })
    .await;
    if dropped > 0 {
        bail!("archive hydration task dropped before completion: {dropped}");
    }
    for (member_index, archive_key, result) in results {
        match result {
            Ok(messages) => loaded_archives.push((member_index, messages)),
            Err(error) => report_nonfatal(
                "chat.record",
                "Failed to load archive chain during hydration",
                format!("{manifest_key_str}:{member_index}:{archive_key}: {error}"),
            ),
        }
    }
    loaded_archives.sort_unstable_by_key(|(member_index, _)| *member_index);
    for (_, messages) in loaded_archives {
        archive_messages.extend(messages);
    }

    if session_stale(guard) {
        bail!("session changed during archive hydration");
    }

    Ok(archive_messages)
}

pub(super) async fn merge_loaded_archive_messages(
    account_id: &str,
    manifest_key_str: &str,
    archive_messages: Vec<FeedMessage>,
    guard: Option<session::SessionGuard>,
) -> Result<(LocalConversation, bool)> {
    if session_stale(guard.as_ref()) {
        bail!("session changed during archive hydration");
    }

    let _store_guard = lock_store(manifest_key_str.as_bytes()).await;
    let mut conv = local_store::load_for_account(account_id, manifest_key_str).await?;
    if session_stale(guard.as_ref()) {
        bail!("session changed during archive hydration");
    }

    let message_count = conv.messages.len();
    conv.messages = merge_messages(mem::take(&mut conv.messages), archive_messages);
    let changed = conv.messages.len() != message_count;
    if changed {
        if session_stale(guard.as_ref()) {
            bail!("session changed during archive hydration");
        }
        local_store::save_for_account(account_id, manifest_key_str, &conv).await?;
    }

    if session_stale(guard.as_ref()) {
        bail!("session changed during archive hydration");
    }

    Ok((conv, changed))
}

async fn merge_archive_messages(
    account_id: &str,
    manifest_key_str: &str,
    feed_metas: &[Option<ParticipantFeedMeta>],
    secret: &SharedSecret,
    budget: &HydrationBudget,
    guard: Option<session::SessionGuard>,
) -> Result<bool> {
    let archive_messages =
        load_archive_messages(manifest_key_str, feed_metas, secret, budget, guard.as_ref()).await?;
    if archive_messages.is_empty() {
        return Ok(false);
    }

    let (_, changed) =
        merge_loaded_archive_messages(account_id, manifest_key_str, archive_messages, guard)
            .await?;
    Ok(changed)
}

pub async fn backfill_conversation_archives(
    account_id: String,
    manifest_key_str: String,
    feed_metas: Vec<Option<ParticipantFeedMeta>>,
    secret: SharedSecret,
    guard: Option<session::SessionGuard>,
) -> Result<bool> {
    let budget = Arc::new(Semaphore::new(config::chat::MAX_HYDRATE_CONCURRENCY));
    merge_archive_messages(
        &account_id,
        &manifest_key_str,
        &feed_metas,
        &secret,
        &budget,
        guard,
    )
    .await
}

pub fn spawn_archive_backfill(
    guard: session::SessionGuard,
    account_id: String,
    manifest_key_str: String,
    feed_metas: Vec<Option<ParticipantFeedMeta>>,
    secret: SharedSecret,
) {
    session::spawn_session_scoped(async move {
        match backfill_conversation_archives(
            account_id,
            manifest_key_str.clone(),
            feed_metas,
            secret,
            Some(guard.clone()),
        )
        .await
        {
            Ok(changed) => {
                if changed && !session_stale(Some(&guard)) {
                    conversation::touch_last_feed_update(&manifest_key_str);
                }
            }
            Err(error) => {
                if session_stale(Some(&guard)) {
                    return;
                }
                report_nonfatal(
                    "chat.record",
                    "Failed to backfill accepted conversation archives",
                    format!("{manifest_key_str}: {error}"),
                );
            }
        }
    });
}

/// Loads all archive pages from a chain of DFLT records, following
/// `ArchiveIndex.next_archive_key` links. Callers sort once when merging.
pub async fn load_archive_chain(
    first_archive_key: &str,
    secret: &SharedSecret,
) -> Result<Vec<FeedMessage>> {
    let mut all_messages = Vec::new();
    let mut current_key_str = first_archive_key.to_owned();

    for _ in 0..config::chat::MAX_ARCHIVE_CHAIN_DEPTH {
        if current_key_str.is_empty() {
            break;
        }
        let archive_key = parse_record_key(&current_key_str)
            .map_err(|error| anyhow::anyhow!("invalid archive chain key: {error}"))?;

        let (index, pages) = sync_manager::with_record(&archive_key, None::<&KeyPair>, |key| {
            let secret = secret.clone();
            let current_key_str = current_key_str.clone();
            async move {
                let index_bytes =
                    store::load_opt(&key, 0, &secret, true, CompressionDomain::Structured)
                        .await?
                        .context("Archive index subkey empty")?;
                let index: ArchiveIndex = from_automerge(&index_bytes).map_err(|error| {
                    anyhow::anyhow!("corrupt ArchiveIndex for {current_key_str}: {error}")
                })?;

                let mut pages = Vec::with_capacity(index.page_count as usize);
                for subkey in 1..=index.page_count {
                    pages.push(
                        store::load_opt(&key, subkey, &secret, true, CompressionDomain::Structured)
                            .await?,
                    );
                }
                Ok((index, pages))
            }
        })
        .await?;

        all_messages.extend(collect_messages(pages));
        current_key_str = index.next_archive_key;
    }

    Ok(all_messages)
}
