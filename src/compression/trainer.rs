//! Background dictionary training task.
//!
//! Trains a unified compression dictionary from learned samples reactively —
//! wakes via `tokio::sync::Notify` when new samples are flushed, or when
//! network status changes. CPU-heavy work runs in `spawn_blocking`.

use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::Context;
use dioxus::prelude::ReadableExt;
use tokio::sync::Notify;
use zstd::bulk::Compressor;
use zstd::dict::from_samples;

use crate::{
    NETWORK_STATUS,
    helpers::{
        async_utils::{now_epoch_millis, now_epoch_secs, sleep_ms},
        spawn, spawn_blocking,
    },
    models::pending_operation::OpType,
    session::epoch::spawn_session_scoped,
    storage::{
        background_errors::report_nonfatal,
        training_status::{set_training_idle, set_training_in_progress},
    },
    sync::orchestrator,
    user::ctx::UserCtx,
};

use super::{codec, samples, training_queue};
use crate::config;

/// Base training samples embedded at compile time (unified structured + chat).
const BASE_SAMPLES: &str = include_str!("../../assets/dict/samples/structured.txt");

/// Notification signal — set by [`sample_collector`] when new samples are persisted.
pub static TRAIN_NOTIFY: Notify = Notify::const_new();
static TRAINER_EPOCH_STARTED: AtomicU64 = AtomicU64::new(u64::MAX);

struct TrainingStatusGuard {
    completed: bool,
}

impl TrainingStatusGuard {
    fn start() -> Self {
        set_training_in_progress();
        Self { completed: false }
    }

    const fn mark_completed(&mut self) {
        self.completed = true;
    }
}

impl Drop for TrainingStatusGuard {
    fn drop(&mut self) {
        set_training_idle(self.completed.then(now_epoch_millis));
    }
}

/// Spawn the background training task.
pub fn spawn_trainer() {
    let epoch = crate::session::epoch::current_epoch();
    if TRAINER_EPOCH_STARTED.swap(epoch, Ordering::SeqCst) == epoch {
        return;
    }
    spawn_session_scoped(async move {
        loop {
            tokio::select! {
                () = TRAIN_NOTIFY.notified() => {}
                () = orchestrator::NETWORK_CHANGED.notified() => {}
                () = sleep_ms(config::compression::TRAINING_INTERVAL_MS) => {}
            }
            if let Err(e) = maybe_train().await {
                report_nonfatal("compression.trainer", "Dictionary training failed", e);
            }
        }
    });
}

/// Check conditions and train if appropriate.
async fn maybe_train() -> anyhow::Result<()> {
    if UserCtx::try_current().is_none() || !NETWORK_STATUS.read().is_attached {
        return Ok(());
    }

    // Debounce — don't train more than once per hour
    let last_training = training_queue::get_last_training().await?;
    let now = now_epoch_secs();
    if now.saturating_sub(last_training) < config::compression::MIN_TRAINING_INTERVAL_SECS {
        return Ok(());
    }

    // Drain any remaining in-flight samples
    samples::flush().await?;

    // Load patterns ONCE
    let (chat_patterns, structured_patterns) = training_queue::load_all_patterns().await?;

    let total = chat_patterns.word_freq.len()
        + chat_patterns.emoji_freq.len()
        + structured_patterns.word_freq.len();

    if total < config::compression::MIN_TRAINING_SAMPLES {
        return Ok(());
    }

    let mut guard = TrainingStatusGuard::start();
    train_and_swap(&chat_patterns, &structured_patterns).await?;
    guard.mark_completed();

    enqueue_dict_publish();

    training_queue::reset_after_training().await
}

/// Train a unified dictionary and hot-swap if improvement is significant.
///
/// Both chat and structured patterns are merged into a single training corpus.
/// CPU-bound work runs in `spawn_blocking`.
async fn train_and_swap(
    chat_patterns: &training_queue::AggregatedPatterns,
    structured_patterns: &training_queue::AggregatedPatterns,
) -> anyhow::Result<()> {
    let next_version = codec::current_version() + 1;

    // Clone data for spawn_blocking (must be 'static)
    let chat_patterns = chat_patterns.clone();
    let structured_patterns = structured_patterns.clone();

    let Some((dict, improvement)) = spawn_blocking(move || {
        let mut all_samples = load_base_samples(BASE_SAMPLES);

        let learned_chat = training_queue::patterns_to_training_samples(&chat_patterns);
        let learned_structured = training_queue::patterns_to_training_samples(&structured_patterns);

        all_samples.extend(learned_chat);
        all_samples.extend(learned_structured);

        if all_samples.is_empty() {
            return Ok::<_, anyhow::Error>(None);
        }

        let refs: Vec<&[u8]> = all_samples.iter().map(Vec::as_slice).collect();
        let dict = from_samples(&refs, config::compression::DICT_SIZE)
            .context("dictionary training failed")?;
        let improvement = compare_improvement(&dict)?;

        Ok(Some((dict, improvement)))
    })
    .await??
    else {
        return Ok(());
    };

    if improvement < config::compression::MIN_IMPROVEMENT_PERCENT {
        return Ok(());
    }

    codec::swap_dict(next_version, dict).await?;

    Ok(())
}

/// Parse base samples from embedded text content.
fn load_base_samples(content: &str) -> Vec<Vec<u8>> {
    content
        .lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            (!trimmed.is_empty() && !trimmed.starts_with('#')).then(|| trimmed.as_bytes().to_vec())
        })
        .collect()
}

/// Compare improvement of new dictionary against current one.
// SAFETY: Precision loss is acceptable; count is a small test-data length used for averaging.
#[allow(clippy::cast_precision_loss)]
fn compare_improvement(new_dict: &[u8]) -> anyhow::Result<f64> {
    let test_data: [&[u8]; 15] = [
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
        b"username\x00alice\x00dob\x0019900101\x00terms_accepted\x00true",
        b"username\x00bob\x00dob\x0019850515\x00terms_accepted\x00true",
        b"issuer\x00Google\x00account_name\x00alice@example.com\x00secret\x00JBSWY3DPEHPK3PXP",
        b"contacts\x00id\x00alice:dhtkey123\x00username\x00alice\x00status\x00active",
        b"nav_order\x00TOTP\x00AI\x00Chat\x00Calendar\x00Calls\x00Account",
    ];

    let version = codec::current_version();

    let Some(current) = codec::get_dict_arc(version) else {
        // No existing dictionary — treat new dict as significant improvement
        return Ok(config::compression::MIN_IMPROVEMENT_PERCENT + 1.0);
    };

    let (total, count) = measure_improvement(&current, new_dict, &test_data)?;
    // count is always > 0: test_data has 15 non-empty items and zstd never
    // produces empty output for non-empty input.
    Ok(total / count as f64)
}

/// Measure compression improvement for a set of test data.
// SAFETY: Precision loss is acceptable; byte sizes are used for compression ratio calculations.
#[allow(clippy::cast_precision_loss)]
fn measure_improvement(
    baseline_dict: &[u8],
    new_dict: &[u8],
    test_data: &[&[u8]],
) -> anyhow::Result<(f64, usize)> {
    let mut baseline_compressor = Compressor::with_dictionary(codec::ZSTD_LEVEL, baseline_dict)?;
    let mut new_compressor = Compressor::with_dictionary(codec::ZSTD_LEVEL, new_dict)?;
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
    let Some(ctx) = UserCtx::try_current() else {
        return;
    };
    if !ctx.has_identity() {
        return;
    }

    spawn(async move {
        if let Err(e) = ctx.enqueue(OpType::DictPublish, Vec::<u8>::new()).await {
            report_nonfatal("compression.trainer", "Failed to enqueue DictPublish", e);
        }
    });
}
