use std::{collections::HashSet, sync::Arc, time::Duration};

use dioxus::logger::tracing::warn;
use tokio::sync::Semaphore;

use crate::{config, storage::background_errors::report_nonfatal, veilid::core::parse_record_key};

use super::hydration::hydrate_conversation;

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
    let mut pending_keys = HashSet::with_capacity(total);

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
            if let Err(error) = hydrate_conversation(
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
                    "Failed to hydrate conversation after pairing: {contact_username} ({conversation_record_key}): {error}"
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
    mut pending_keys: HashSet<String>,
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
                Err(error) => {
                    warn!("Hydration task panicked: {error}");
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
