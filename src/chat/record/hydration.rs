//! Cold-start conversation hydration and failed-hydration tracking.

use std::{sync::Arc, time::Duration};

use anyhow::{Context, Result};
use dioxus::logger::tracing::warn;
use tokio::sync::Semaphore;
use veilid_core::{RecordKey, SharedSecret};

use crate::{
    chat::{
        feed::{ArchiveIndex, FeedMessage, MessagePage, ParticipantFeedMeta},
        manifest::{
            ConvSubkey, ConversationKeyRing, ConversationManifest, ConversationRoster,
        },
    },
    compression::codec::CompressionDomain,
    config,
    helpers::encryption::unwrap_conversation_key,
    storage::{
        automerge::from_automerge,
        background_errors::report_nonfatal,
    },
    veilid::core::parse_record_key,
    veilid::{store, sync_manager},
};

use super::member_page_subkey;
use super::member_feed_subkey;

/// Collects and sorts messages from raw page bytes.
pub(super) fn collect_sorted_messages(pages: Vec<Option<Vec<u8>>>) -> Vec<FeedMessage> {
    let mut messages = Vec::new();
    for raw in pages.into_iter().flatten() {
        if let Ok(page) = from_automerge::<MessagePage>(&raw) {
            messages.extend(page.messages);
        }
    }
    messages.sort_by_key(|m| m.timestamp);
    messages
}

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
) -> Result<super::super::storage::LocalConversation> {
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
                    .and_then(|b| {
                        from_automerge::<ParticipantFeedMeta>(&b)
                            .inspect_err(|e| {
                                warn!("Corrupt ParticipantFeedMeta for member {i}: {e}");
                            })
                            .ok()
                    }),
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
    let mut conv = super::super::storage::LocalConversation::with_conv_key(&secret);
    conv.manifest = manifest;
    conv.roster = roster;
    conv.key_ring = key_ring;
    conv.messages = all_messages;
    if let Some(meta) = my_feed_meta {
        conv.my_feed_meta = meta;
    }
    super::super::storage::save_for_account(account_id, manifest_key_str, &conv).await?;

    Ok(conv)
}

/// Loads all archive pages from a chain of DFLT records, following
/// `ArchiveIndex.next_archive_key` links. Returns all messages sorted by timestamp.
async fn load_archive_chain(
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
                .map_or_else(ArchiveIndex::default, |b| {
                    from_automerge::<ArchiveIndex>(&b).unwrap_or_else(|e| {
                        warn!("Corrupt ArchiveIndex in archive chain, using default: {e}");
                        ArchiveIndex::default()
                    })
                });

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

/// Result of a bulk hydration run.
pub struct HydrationResult {
    /// Conversation keys that failed to hydrate.
    pub failed: Vec<String>,
    /// Number of conversations that hydrated successfully.
    pub succeeded: usize,
    /// Total number of conversations attempted.
    pub total: usize,
    /// Whether the operation was cut short by timeout.
    pub timed_out: bool,
}

/// Hydrates ALL conversations from the `ConversationIndex` — pulls every
/// conversation's key ring, manifest, roster, and message history from DHT.
///
/// Called during new-device pairing to ensure all data is cached locally
/// before the old device potentially goes offline. Individual conversation
/// failures are logged and skipped (non-fatal).
///
/// `on_start` is called once with the total conversation count before tasks are spawned.
/// `on_progress` is called after each conversation completes (success or failure)
/// from the `JoinSet` drain loop — safe for `GlobalSignal` writes when the caller
/// is running inside a Dioxus `spawn` context.
///
/// The overall operation is bounded by `config::chat::HYDRATION_TIMEOUT_SECS`.
pub async fn hydrate_all_conversations(
    account_id: &str,
    my_identity_key: &str,
    keypair: &veilid_core::KeyPair,
    on_start: impl FnOnce(usize),
    on_progress: impl Fn(bool),
) -> HydrationResult {
    let Ok(index) = crate::storage::store_trait::load_local::<
        super::super::models::conversation::ConversationIndex,
    >(account_id.as_bytes())
    .await
    else {
        report_nonfatal(
            "chat.record",
            "Failed to load ConversationIndex for hydration",
            "load_local error",
        );
        return HydrationResult {
            failed: Vec::new(),
            succeeded: 0,
            total: 0,
            timed_out: false,
        };
    };

    let total = index.conversations.len();
    on_start(total);
    let semaphore = Arc::new(Semaphore::new(config::chat::MAX_HYDRATE_CONCURRENCY));
    let mut tasks = tokio::task::JoinSet::new();
    let mut pending_keys: std::collections::HashSet<String> = std::collections::HashSet::with_capacity(total);

    for entry in index.conversations.values() {
        let conversation_record_key = entry.conversation_record_key.clone();
        let contact_username = entry.contact_username.clone();
        let Ok(manifest_key) = parse_record_key(&conversation_record_key) else {
            warn!("Invalid conversation key during hydration: {conversation_record_key}");
            // total includes this entry but no task is spawned — completed/total won't reach 100% if keys are malformed
            continue;
        };
        pending_keys.insert(conversation_record_key.clone());
        let sem = Arc::clone(&semaphore);
        let account_id = account_id.to_owned();
        let my_identity_key = my_identity_key.to_owned();
        let keypair = keypair.clone();
        let task = async move {
            let Ok(_permit) = sem.acquire_owned().await else {
                warn!("Failed to acquire hydration permit: {conversation_record_key}");
                return (conversation_record_key, false);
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
                warn!(
                    "Failed to hydrate conversation after pairing: \
                     {contact_username} ({conversation_record_key}): {e}",
                );
                return (conversation_record_key, false);
            }
            (conversation_record_key, true)
        };
        // On wasm32, task types are !Send (KeyPair/SharedSecret lack Send impls
        // in the wasm crypto backend). Dioxus's WASM executor runs in a single-
        // threaded environment with an ambient LocalSet, so spawn_local is both
        // required (compile) and safe (runtime).
        #[cfg(target_arch = "wasm32")]
        tasks.spawn_local(task);
        #[cfg(not(target_arch = "wasm32"))]
        tasks.spawn(task);
    }

    let (succeeded, failed, timed_out) =
        await_hydration_results(tasks, pending_keys, on_progress).await;

    // Report failures from the Dioxus-safe caller context (not from JoinSet tasks).
    if !failed.is_empty() {
        report_nonfatal(
            "chat.record",
            "Some conversations failed to hydrate after pairing",
            format!("{} conversation(s): {}", failed.len(), failed.join(", ")),
        );
    }

    HydrationResult {
        failed,
        succeeded,
        total,
        timed_out,
    }
}

/// Drains a `JoinSet` of hydration tasks to completion or timeout, returning
/// `(succeeded, failed_keys, timed_out)`. On timeout all remaining tasks are
/// aborted and their keys are appended to `failed_keys`.
async fn await_hydration_results(
    mut tasks: tokio::task::JoinSet<(String, bool)>,
    mut pending_keys: std::collections::HashSet<String>,
    on_progress: impl Fn(bool),
) -> (usize, Vec<String>, bool) {
    let mut succeeded = 0usize;
    let deadline = Duration::from_secs(config::chat::HYDRATION_TIMEOUT_SECS);
    let mut failed = Vec::new();
    let mut timed_out = false;

    if let Err(_timeout) = crate::helpers::async_utils::timeout(deadline, async {
        while let Some(result) = tasks.join_next().await {
            match result {
                Ok((key, true)) => {
                    on_progress(true);
                    pending_keys.remove(&key);
                    succeeded += 1;
                }
                Ok((key, false)) => {
                    on_progress(false);
                    pending_keys.remove(&key);
                    failed.push(key);
                }
                Err(e) => {
                    warn!("Hydration task panicked: {e}");
                    on_progress(false);
                    // NOTE: The panicked task's key cannot be recovered from JoinError.
                    // If a timeout also fires, that key may trigger a second on_progress(false).
                    // Panics are bugs; panic + timeout is doubly exceptional.
                }
            }
        }
    })
    .await
    {
        warn!("Conversation hydration timed out after {deadline:?}");
        timed_out = true;
        tasks.abort_all();
        // Keys still in pending_keys were aborted mid-flight — treat as failed for retry.
        for key in pending_keys {
            on_progress(false);
            failed.push(key);
        }
    }

    (succeeded, failed, timed_out)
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
    let text = String::from_utf8(bytes).map_err(|e| {
        report_nonfatal(
            "chat.record",
            "Corrupt failed-hydration tracker (invalid UTF-8)",
            format!("{account_id}: {e}"),
        );
        anyhow::anyhow!("invalid UTF-8 in failed hydration tracker")
    })?;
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
