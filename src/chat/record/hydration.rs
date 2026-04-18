//! Cold-start conversation hydration and failed-hydration tracking.

use std::{collections::HashSet, mem, sync::Arc, time::Duration};

use anyhow::{Context, Result, bail};
use dioxus::logger::tracing::warn;
use tokio::sync::Semaphore;
use veilid_core::{RecordKey, SharedSecret};

use crate::{
    chat::{
        conversation,
        feed::{
            ArchiveIndex, FeedMessage, MessagePage, ParticipantFeedMeta, message_dedup_key,
            message_sort_key, sort_messages,
        },
        local_store::{self, LocalConversation},
        manifest::{ConvSubkey, ConversationKeyRing, ConversationManifest, ConversationRoster},
    },
    compression::codec::CompressionDomain,
    config,
    helpers::{
        bounded_concurrency::map_bounded_with_semaphore, encryption::unwrap_conversation_key,
        store_lock::lock_store,
    },
    session::epoch as session,
    storage::{automerge::from_automerge, background_errors::report_nonfatal},
    veilid::core::parse_record_key,
    veilid::{store, sync_manager},
};

use super::member_feed_subkey;
use super::member_page_subkey;

type HydrationBudget = Arc<Semaphore>;

/// Collects messages from raw page bytes without sorting; callers sort once at the end.
pub(super) fn collect_messages(pages: Vec<Option<Vec<u8>>>) -> Vec<FeedMessage> {
    let mut messages = Vec::new();
    for raw in pages.into_iter().flatten() {
        if let Ok(page) = from_automerge::<MessagePage>(&raw) {
            messages.extend(page.messages);
        }
    }
    messages
}

fn merge_messages(mut existing: Vec<FeedMessage>, incoming: Vec<FeedMessage>) -> Vec<FeedMessage> {
    if incoming.is_empty() {
        return existing;
    }

    existing.reserve(incoming.len());
    let mut seen = HashSet::with_capacity(existing.len().saturating_add(incoming.len()));
    for message in &existing {
        seen.insert(message_dedup_key(message, None));
    }

    let mut needs_sort = false;
    let mut last_sort_key = existing.last().map(message_sort_key);
    for message in incoming {
        if seen.contains(&message_dedup_key(&message, None)) {
            continue;
        }
        let sort_key = message_sort_key(&message);
        if last_sort_key.is_some_and(|last| sort_key < last) {
            needs_sort = true;
        }
        existing.push(message);
        if let Some(inserted) = existing.last() {
            seen.insert(message_dedup_key(inserted, None));
            last_sort_key = Some(message_sort_key(inserted));
        }
    }

    if needs_sort {
        sort_messages(&mut existing);
    }
    existing
}

fn session_stale(guard: Option<&session::SessionGuard>) -> bool {
    guard.is_some_and(|guard| !guard.is_current())
}

struct LoadedConversationHeadState {
    key_ring: ConversationKeyRing,
    secret: SharedSecret,
    manifest: ConversationManifest,
    roster: ConversationRoster,
    head_messages: Vec<FeedMessage>,
    feed_metas: Vec<Option<ParticipantFeedMeta>>,
    member_index: usize,
}

pub struct HeadHydration {
    pub conv: LocalConversation,
    pub member_index: usize,
    pub feed_metas: Vec<Option<ParticipantFeedMeta>>,
}

fn decode_feed_meta(
    raw: Option<Vec<u8>>,
    manifest_key_str: &str,
    member_index: usize,
) -> Option<ParticipantFeedMeta> {
    raw.and_then(|bytes| {
        from_automerge::<ParticipantFeedMeta>(&bytes)
            .inspect_err(|e| {
                report_nonfatal(
                    "chat.record",
                    "Failed to decode participant feed meta during hydration",
                    format!("{manifest_key_str}:{member_index}: {e}"),
                );
            })
            .ok()
    })
}

async fn load_member_head_state(
    key: &RecordKey,
    secret: &SharedSecret,
    member_count: usize,
    manifest_key_str: &str,
    budget: &HydrationBudget,
) -> Result<(Vec<Option<Vec<u8>>>, Vec<Option<ParticipantFeedMeta>>)> {
    let mut loaded = Vec::with_capacity(member_count);
    let (results, dropped) = map_bounded_with_semaphore(0..member_count, Arc::clone(budget), {
        let key = key.clone();
        let manifest_key_str = manifest_key_str.to_owned();
        let secret = secret.clone();
        move |member_index| {
            let key = key.clone();
            let manifest_key_str = manifest_key_str.clone();
            let secret = secret.clone();
            async move {
                let page = store::load_opt(
                    &key,
                    member_page_subkey(member_index),
                    &secret,
                    true,
                    CompressionDomain::Structured,
                )
                .await?;
                let feed_meta = decode_feed_meta(
                    store::load_opt(
                        &key,
                        member_feed_subkey(member_index),
                        &secret,
                        true,
                        CompressionDomain::Structured,
                    )
                    .await?,
                    &manifest_key_str,
                    member_index,
                );
                Ok::<(usize, Option<Vec<u8>>, Option<ParticipantFeedMeta>), anyhow::Error>((
                    member_index,
                    page,
                    feed_meta,
                ))
            }
        }
    })
    .await;
    if dropped > 0 {
        bail!("member hydration task dropped before completion: {dropped}");
    }
    for result in results {
        loaded.push(result?);
    }
    loaded.sort_unstable_by_key(|(member_index, _, _)| *member_index);

    let mut pages = Vec::with_capacity(member_count);
    let mut feed_metas = Vec::with_capacity(member_count);
    for (_, page, feed_meta) in loaded {
        pages.push(page);
        feed_metas.push(feed_meta);
    }
    Ok((pages, feed_metas))
}

async fn load_conversation_head_state(
    manifest_key: RecordKey,
    manifest_key_str: &str,
    my_identity_key: &str,
    keypair: &veilid_core::KeyPair,
    guard: &session::SessionGuard,
    budget: &HydrationBudget,
) -> Result<LoadedConversationHeadState> {
    let my_identity_key = my_identity_key.to_owned();
    let member_identity_key = my_identity_key.clone();
    let keypair = keypair.clone();
    let budget = Arc::clone(budget);
    let manifest_key_str = manifest_key_str.to_owned();

    let (key_ring, secret, manifest, roster, head_messages, feed_metas) =
        sync_manager::with_record(manifest_key, None, |key| async move {
            let key_ring_bytes = store::load_unencrypted(&key, ConversationKeyRing::SUBKEY, true)
                .await?
                .context("Key ring subkey empty")?;
            let key_ring: ConversationKeyRing = from_automerge(&key_ring_bytes)?;
            let entry = key_ring
                .find_entry(&my_identity_key)
                .context("Not in key ring")?;
            let secret =
                unwrap_conversation_key(&entry.wrapped_key, &keypair, &key_ring.owner_identity_key)
                    .await?;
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
            let manifest: ConversationManifest = from_automerge(&manifest_bytes)?;
            let roster: ConversationRoster = from_automerge(&roster_bytes)?;
            let (pages, feed_metas) = load_member_head_state(
                &key,
                &secret,
                roster.members.len(),
                &manifest_key_str,
                &budget,
            )
            .await?;
            Ok((
                key_ring,
                secret,
                manifest,
                roster,
                collect_messages(pages),
                feed_metas,
            ))
        })
        .await?;

    if !guard.is_current() {
        bail!("session changed during conversation hydration");
    }

    let member_index = roster
        .members
        .iter()
        .position(|member| member.identity_key == member_identity_key)
        .context("Current user not present in conversation roster")?;

    Ok(LoadedConversationHeadState {
        key_ring,
        secret,
        manifest,
        roster,
        head_messages,
        feed_metas,
        member_index,
    })
}

fn build_head_hydration(
    mut conv: LocalConversation,
    loaded: LoadedConversationHeadState,
    manifest_key_str: &str,
) -> HeadHydration {
    let LoadedConversationHeadState {
        key_ring,
        secret,
        manifest,
        roster,
        head_messages,
        feed_metas,
        member_index,
    } = loaded;

    conv.manifest = manifest;
    conv.roster = roster;
    conv.key_ring = key_ring;
    conv.set_conv_key(&secret);
    conv.messages = merge_messages(mem::take(&mut conv.messages), head_messages);
    if let Some(feed_meta) = feed_metas.get(member_index).cloned().flatten() {
        conv.my_feed_meta = feed_meta;
    } else {
        warn!(
            "Missing self feed meta during hydration for conversation {manifest_key_str}; keeping local/default state"
        );
    }

    HeadHydration {
        conv,
        member_index,
        feed_metas,
    }
}

pub async fn hydrate_conversation_heads(
    manifest_key: RecordKey,
    manifest_key_str: &str,
    account_id: &str,
    my_identity_key: &str,
    keypair: &veilid_core::KeyPair,
    budget: &Arc<Semaphore>,
) -> Result<HeadHydration> {
    let guard = session::SessionGuard::capture();
    let loaded = load_conversation_head_state(
        manifest_key,
        manifest_key_str,
        my_identity_key,
        keypair,
        &guard,
        budget,
    )
    .await?;

    if !guard.is_current() {
        bail!("session changed during conversation hydration");
    }

    let hydrated = build_head_hydration(
        local_store::load_for_account(account_id, manifest_key_str).await?,
        loaded,
        manifest_key_str,
    );

    if !guard.is_current() {
        bail!("session changed during conversation hydration");
    }

    local_store::save_for_account(account_id, manifest_key_str, &hydrated.conv).await?;

    Ok(hydrated)
}

async fn load_archive_messages(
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
            Err(e) => report_nonfatal(
                "chat.record",
                "Failed to load archive chain during hydration",
                format!("{manifest_key_str}:{member_index}:{archive_key}: {e}"),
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

async fn merge_loaded_archive_messages(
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
            Err(e) => {
                if session_stale(Some(&guard)) {
                    return;
                }
                report_nonfatal(
                    "chat.record",
                    "Failed to backfill accepted conversation archives",
                    format!("{manifest_key_str}: {e}"),
                );
            }
        }
    });
}

/// Pulls a single conversation's full state from DHT (key ring, manifest,
/// roster, all member head pages) and saves it locally.
///
/// Persists hydrated head state before archive backfill so watcher/signal paths
/// can authenticate the conversation while archive loads are still in flight.
///
/// Used during new-device pairing and lazy on-open recovery. Failures on
/// individual conversations are non-fatal and logged.
pub async fn hydrate_conversation(
    manifest_key: RecordKey,
    manifest_key_str: &str,
    account_id: &str,
    my_identity_key: &str,
    keypair: &veilid_core::KeyPair,
    budget: &Arc<Semaphore>,
) -> Result<LocalConversation> {
    let guard = session::SessionGuard::capture();
    let loaded = load_conversation_head_state(
        manifest_key,
        manifest_key_str,
        my_identity_key,
        keypair,
        &guard,
        budget,
    )
    .await?;

    if !guard.is_current() {
        bail!("session changed during conversation hydration");
    }

    let hydrated = build_head_hydration(
        local_store::load_for_account(account_id, manifest_key_str).await?,
        loaded,
        manifest_key_str,
    );

    if !guard.is_current() {
        bail!("session changed during conversation hydration");
    }

    local_store::save_for_account(account_id, manifest_key_str, &hydrated.conv).await?;

    let archive_messages = load_archive_messages(
        manifest_key_str,
        &hydrated.feed_metas,
        &hydrated.conv.conv_secret(),
        budget,
        Some(&guard),
    )
    .await?;
    if archive_messages.is_empty() {
        return Ok(hydrated.conv);
    }

    if !guard.is_current() {
        bail!("session changed during conversation hydration");
    }

    let (conv, _) = merge_loaded_archive_messages(
        account_id,
        manifest_key_str,
        archive_messages,
        Some(guard.clone()),
    )
    .await?;
    Ok(conv)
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
            .map_err(|e| anyhow::anyhow!("invalid archive chain key: {e}"))?;

        let (index, pages) = sync_manager::with_record(archive_key, None, |key| {
            let secret = secret.clone();
            let current_key_str = current_key_str.clone();
            async move {
                let index_bytes =
                    store::load_opt(&key, 0, &secret, true, CompressionDomain::Structured)
                        .await?
                        .context("Archive index subkey empty")?;
                let index: ArchiveIndex = from_automerge(&index_bytes).map_err(|e| {
                    anyhow::anyhow!("corrupt ArchiveIndex for {current_key_str}: {e}")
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
    let budget = Arc::new(Semaphore::new(config::chat::MAX_HYDRATE_CONCURRENCY));
    let mut tasks = tokio::task::JoinSet::new();
    let mut invalid_keys = Vec::new();
    let mut pending_keys: std::collections::HashSet<String> =
        std::collections::HashSet::with_capacity(total);

    for entry in index.conversations.values() {
        let conversation_record_key = entry.conversation_record_key.clone();
        let contact_username = entry.contact_username.clone();
        let Ok(manifest_key) = parse_record_key(&conversation_record_key) else {
            warn!("Invalid conversation key during hydration: {conversation_record_key}");
            on_progress(false);
            invalid_keys.push(conversation_record_key);
            continue;
        };
        pending_keys.insert(conversation_record_key.clone());
        let budget = Arc::clone(&budget);
        let account_id = account_id.to_owned();
        let my_identity_key = my_identity_key.to_owned();
        let keypair = keypair.clone();
        let task = async move {
            if let Err(e) = hydrate_conversation(
                manifest_key,
                &conversation_record_key,
                &account_id,
                &my_identity_key,
                &keypair,
                &budget,
            )
            .await
            {
                warn!(
                    "Failed to hydrate conversation after pairing: {contact_username} ({conversation_record_key}): {e}"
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

    let (succeeded, mut failed, timed_out) =
        await_hydration_results(tasks, pending_keys, on_progress).await;
    failed.extend(invalid_keys);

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
    crate::veilid::table_store::delete(FAILED_HYDRATION_TABLE, 1, 0, &hydration_key(account_id))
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

    let budget = Arc::new(Semaphore::new(config::chat::MAX_HYDRATE_CONCURRENCY));
    let dht_key_str = ctx.dht_key.as_ref();
    let mut still_failed = Vec::new();
    for key_str in &keys {
        let Ok(manifest_key) = parse_record_key(key_str) else {
            continue;
        };
        if hydrate_conversation(manifest_key, key_str, account_id, dht_key_str, kp, &budget)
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
