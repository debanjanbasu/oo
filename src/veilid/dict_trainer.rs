//! Background dictionary training task.
//!
//! Trains compression dictionaries from learned samples reactively — wakes
//! via `tokio::sync::Notify` when new samples are flushed, or when network
//! status changes. CPU-heavy work (zstd training, validation) runs in
//! `spawn_blocking` to avoid blocking the Dioxus runtime.

use dioxus::logger::tracing::{debug, warn};
use dioxus::prelude::ReadableExt;
use tokio::sync::Notify;
use zstd::bulk::Compressor;

use crate::helpers::{
    async_utils::{now_epoch_millis, now_epoch_secs, sleep_ms},
    spawn, spawn_blocking,
    sync::{TrainingState, TRAINING_STATUS},
};
use super::{
    compression::{self, train_dictionary, CompressionDomain},
    pending_ops,
    sample_collector,
    task_orchestrator::{get_task_orchestrator, NetworkStatus},
    training_queue,
};
use crate::{models::pending_operation::{OpType, PendingOperation}, USER};

/// Minimum samples before training can occur.
const MIN_SAMPLES: usize = 1000;

/// Minimum interval between training runs (1 hour in seconds).
const MIN_INTERVAL_SECS: u64 = 3600;

/// Fallback check interval (1 hour).
const FALLBACK_INTERVAL_MS: u64 = 3_600_000;

/// Dictionary size for training.
const DICT_SIZE: usize = 16_384;

/// Minimum improvement percentage to swap dictionary.
const MIN_IMPROVEMENT_PERCENT: f64 = 1.0;

/// Base chat samples embedded at compile time.
const BASE_CHAT_SAMPLES: &str = include_str!("../../assets/dict/samples/chat.txt");

/// Base structured samples embedded at compile time.
const BASE_STRUCTURED_SAMPLES: &str = include_str!("../../assets/dict/samples/structured.txt");

/// Notification signal — set by [`sample_collector`] when new samples are persisted.
pub static TRAIN_NOTIFY: Notify = Notify::const_new();

/// Spawn the background training task.
pub fn spawn_trainer() {
    spawn(async {

        debug!("Starting dictionary trainer background task");

        let orchestrator = get_task_orchestrator().await;
        let mut state_rx = orchestrator.subscribe();

        loop {
            tokio::select! {
                () = TRAIN_NOTIFY.notified() => {
                    if let Err(e) = maybe_train().await {
                        warn!("Dictionary training failed: {e}");
                    }
                }
                res = state_rx.changed() => {
                    if res.is_ok()
                        && let Err(e) = maybe_train().await {
                            warn!("Dictionary training failed: {e}");
                    }
                }
                () = sleep_ms(FALLBACK_INTERVAL_MS) => {
                    if let Err(e) = maybe_train().await {
                        warn!("Dictionary training failed: {e}");
                    }
                }
            }
        }
    });
}

/// Check conditions and train if appropriate.
async fn maybe_train() -> anyhow::Result<()> {
    let orchestrator = get_task_orchestrator().await;
    let state = orchestrator.get_system_state();

    if state.network_status == NetworkStatus::Offline {
        return Ok(());
    }

    // Debounce — don't train more than once per hour
    let last_training = training_queue::get_last_training().await?;
    let now = now_epoch_secs();
    if now.saturating_sub(last_training) < MIN_INTERVAL_SECS {
        return Ok(());
    }

    // Drain any remaining in-flight samples
    sample_collector::flush().await?;

    // Load patterns ONCE
    let (chat_patterns, structured_patterns) = training_queue::load_all_patterns().await?;

    let total = chat_patterns.word_freq.len()
        + chat_patterns.emoji_freq.len()
        + structured_patterns.word_freq.len();

    if total < MIN_SAMPLES {
        return Ok(());
    }

    debug!(
        "Training dictionaries from {} chat patterns, {} structured patterns",
        chat_patterns.word_freq.len(),
        structured_patterns.word_freq.len()
    );

    // Set training status before starting
    *TRAINING_STATUS.write() = TrainingState::InProgress;

    let result = train_and_swap(&chat_patterns, &structured_patterns).await;

    // Clear training status and record completion time
    {
        let trained_at = result.as_ref().ok().map(|()| now_epoch_millis());
        *TRAINING_STATUS.write() = TrainingState::Idle { last_trained_epoch_ms: trained_at };
    }

    result?;

    enqueue_dict_publish();

    training_queue::reset_after_training().await
}

/// Train dictionaries and hot-swap if improvement is significant.
///
/// CPU-bound work (`train_dictionary`, `validate_improvement`) runs in
/// `spawn_blocking` to avoid blocking the Dioxus runtime.
async fn train_and_swap(
    chat_patterns: &training_queue::AggregatedPatterns,
    structured_patterns: &training_queue::AggregatedPatterns,
) -> anyhow::Result<()> {
    let next_version = compression::current_version() + 1;

    // Clone data for spawn_blocking (must be 'static)
    let chat_patterns = chat_patterns.clone();
    let structured_patterns = structured_patterns.clone();

    let (chat_dict, struct_dict, improvement) = spawn_blocking(move || {
        let base_chat = load_base_samples(BASE_CHAT_SAMPLES);
        let base_structured = load_base_samples(BASE_STRUCTURED_SAMPLES);

        let learned_chat = training_queue::patterns_to_training_samples(&chat_patterns);
        let learned_structured = training_queue::patterns_to_training_samples(&structured_patterns);

        let mut chat_samples = base_chat;
        chat_samples.extend(learned_chat);
        let mut structured_samples = base_structured;
        structured_samples.extend(learned_structured);

        let chat_refs: Vec<&[u8]> = chat_samples.iter().map(Vec::as_slice).collect();
        let struct_refs: Vec<&[u8]> = structured_samples.iter().map(Vec::as_slice).collect();

        let chat_dict = train_dictionary(&chat_refs, DICT_SIZE)?;
        let struct_dict = train_dictionary(&struct_refs, DICT_SIZE)?;
        let improvement = compare_improvement(&chat_dict, &struct_dict)?;

        Ok::<_, anyhow::Error>((chat_dict, struct_dict, improvement))
    }).await??;

    if improvement < MIN_IMPROVEMENT_PERCENT {
        debug!(
            "Skipping swap: only {:.2}% improvement (need {:.1}%)",
            improvement, MIN_IMPROVEMENT_PERCENT
        );
        return Ok(());
    }

    let chat_len = chat_dict.len();
    let struct_len = struct_dict.len();
    compression::swap_both_dicts(next_version, chat_dict, struct_dict).await?;

    debug!(
        "Dictionary v{} trained and swapped: {:.1}% improvement, {} chat bytes, {} structured bytes",
        next_version, improvement, chat_len, struct_len
    );

    Ok(())
}

/// Parse base samples from embedded text content.
fn load_base_samples(content: &str) -> Vec<Vec<u8>> {
    content
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| line.as_bytes().to_vec())
        .collect()
}

/// Compare improvement of new dictionaries against current ones.
#[allow(clippy::cast_precision_loss)]
fn compare_improvement(chat_dict: &[u8], struct_dict: &[u8]) -> anyhow::Result<f64> {
    let chat_test: [&[u8]; 10] = [
        b"alice: Hey! How's it going?",
        b"bob: Pretty good! Just finished lunch",
        b"alice: Nice! What did you have?",
        b"bob: Homemade pizza, turned out great!",
        b"system: User joined the conversation",
        b"alice: You should come over sometime!",
        b"bob: I'd love that! When?",
        b"alice: How about this weekend?",
        b"bob: Works for me! Saturday afternoon?",
        b"alice: Perfect! I'll send you the address",
    ];
    let struct_test: [&[u8]; 5] = [
        b"username\x00alice\x00dob\x0019900101\x00terms_accepted\x00true",
        b"username\x00bob\x00dob\x0019850515\x00terms_accepted\x00true",
        b"issuer\x00Google\x00account_name\x00alice@example.com\x00secret\x00JBSWY3DPEHPK3PXP",
        b"contacts\x00id\x00alice:dhtkey123\x00username\x00alice\x00status\x00active",
        b"nav_order\x00TOTP\x00AI\x00Chat\x00Calendar\x00Calls\x00Account",
    ];

    let version = compression::current_version();
    let mut total = 0.0f64;
    let mut count = 0usize;

    if let Some(current) = compression::get_dict_bytes(CompressionDomain::Chat, version) {
        let (imp, n) = measure_improvement(&current, chat_dict, &chat_test)?;
        total += imp;
        count += n;
    }
    if let Some(current) = compression::get_dict_bytes(CompressionDomain::Structured, version) {
        let (imp, n) = measure_improvement(&current, struct_dict, &struct_test)?;
        total += imp;
        count += n;
    }

    // When no existing dictionaries exist (count == 0), treat new dicts as
    // a significant improvement so the first training is not skipped.
    Ok(if count > 0 { total / count as f64 } else { MIN_IMPROVEMENT_PERCENT + 1.0 })
}

/// Measure compression improvement for a set of test data.
#[allow(clippy::cast_precision_loss)]
fn measure_improvement(
    baseline_dict: &[u8],
    new_dict: &[u8],
    test_data: &[&[u8]],
) -> anyhow::Result<(f64, usize)> {
    let mut baseline_compressor = Compressor::with_dictionary(compression::ZSTD_LEVEL, baseline_dict)?;
    let mut new_compressor = Compressor::with_dictionary(compression::ZSTD_LEVEL, new_dict)?;
    let mut total = 0.0f64;
    let mut count = 0usize;

    for data in test_data {
        let baseline_size = baseline_compressor.compress(data)?.len() as f64;
        let new_size = new_compressor.compress(data)?.len() as f64;
        if baseline_size > 0.0 {
            total = ((baseline_size - new_size) / baseline_size).mul_add(100.0, total);
            count += 1;
        }
    }

    Ok((total, count))
}

// ── DHT Publishing via pending_ops ────────────────────────────────────────────

/// Enqueue a `DictPublish` operation after successful training.
fn enqueue_dict_publish() {
    let username = {
        let user_guard = USER.read();
        let Some(user) = user_guard.as_ref() else {
            return;
        };
        if user.dht_key().is_empty() {
            return;
        }
        user.username().to_string()
    };

    spawn(async move {
        let seq = match pending_ops::next_sequence_number().await {
            Ok(s) => s,
            Err(e) => {
                warn!("Failed to get sequence number for DictPublish: {e}");
                return;
            }
        };
        let op = PendingOperation::new(&username, OpType::DictPublish, Vec::new(), seq);
        if let Err(e) = pending_ops::enqueue(op).await {
            warn!("Failed to enqueue DictPublish: {e}");
        }
    });
}
