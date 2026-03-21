//! Background dictionary training task.
//!
//! Periodically retrains compression dictionaries from learned samples.
//! Only trains when:
//! - App is idle (no recent user activity)
//! - Network is available (for DHT sync)
//! - Sufficient samples collected or minimum interval passed
//!
//! Uses versioned dictionaries to ensure backward compatibility with
//! existing compressed data. New dictionaries are saved as version N+1.

use dioxus::{logger::tracing::{info, warn}, prelude::ReadableExt};
use std::str::FromStr;
use zstd::bulk::Compressor;

#[cfg(unix)]
use std::os::unix::fs::symlink;

use super::{
    compression::{self, train_dictionary},
    dict_sync,
    sample_collector,
    task_orchestrator::{get_task_orchestrator, NetworkStatus},
    training_queue,
};
use crate::helpers::async_utils::{now_epoch_secs, sleep_ms};
use crate::USER;

/// Minimum samples before training can occur.
const MIN_SAMPLES: usize = 1000;

/// Minimum interval between training runs (24 hours in seconds).
const MIN_INTERVAL_SECS: u64 = 86_400;

/// Training interval check (1 minute).
const CHECK_INTERVAL_SECS: u64 = 60;

/// Dictionary size for training.
const DICT_SIZE: usize = 16_384;

/// Minimum improvement percentage to swap dictionary.
const MIN_IMPROVEMENT_PERCENT: f64 = 1.0;

/// Spawn the background training task.
pub fn spawn() {
    dioxus::prelude::spawn(async {
        info!("Starting dictionary trainer background task");

        loop {
            // Wait before checking
            sleep_ms(CHECK_INTERVAL_SECS * 1000).await;

            // Check if we should train
            if let Err(e) = maybe_train().await {
                warn!("Training check failed: {:?}", e);
            }
        }
    });
}

/// Check conditions and train if appropriate.
async fn maybe_train() -> anyhow::Result<()> {
    // Check network status
    let orchestrator = get_task_orchestrator().await;
    let state = orchestrator.get_system_state();

    if state.network_status == NetworkStatus::Offline {
        // Skip training while offline
        return Ok(());
    }

    // Check last training time
    let last_training = training_queue::get_last_training().await?;
    let now = now_epoch_secs();

    if now - last_training < MIN_INTERVAL_SECS {
        // Not enough time has passed
        return Ok(());
    }

    // Check sample count
    let (chat_count, structured_count) = training_queue::get_sample_count()?;

    if chat_count < MIN_SAMPLES && structured_count < MIN_SAMPLES {
        // Not enough samples yet
        return Ok(());
    }

    // Flush any pending samples from collector
    sample_collector::flush()?;

    // Load all patterns
    let (chat_patterns, structured_patterns) = training_queue::load_all_patterns()?;

    // Check if we have enough data
    if chat_patterns.word_freq.is_empty() && structured_patterns.word_freq.is_empty() {
        return Ok(());
    }

    info!(
        "Training dictionaries from {} chat patterns, {} structured patterns",
        chat_patterns.word_freq.len(),
        structured_patterns.word_freq.len()
    );

    // Train
    train_and_swap(&chat_patterns, &structured_patterns)?;

    // Publish new dictionaries to DHT (fire-and-forget)
    publish_dict_to_dht();

    // Update training timestamp and clear samples
    training_queue::update_training_timestamp().await?;
    training_queue::clear_patterns().await?;

    Ok(())
}

/// Train dictionaries and hot-swap if improvement is significant.
fn train_and_swap(
    chat_patterns: &training_queue::AggregatedPatterns,
    structured_patterns: &training_queue::AggregatedPatterns,
) -> anyhow::Result<()> {
    // Get next version number
    let next_version = compression::current_version() + 1;

    // Load base samples
    let base_chat = load_base_samples("assets/dict/samples/chat.txt")?;
    let base_structured = load_base_samples("assets/dict/samples/structured.txt")?;

    // Convert learned patterns to training samples
    let learned_chat = training_queue::patterns_to_training_samples(&chat_patterns);
    let learned_structured = training_queue::patterns_to_training_samples(&structured_patterns);

    // Merge with base samples
    let mut chat_samples = base_chat;
    chat_samples.extend(learned_chat);

    let mut structured_samples = base_structured;
    structured_samples.extend(learned_structured);

    // Convert to slices for zstd
    let chat_refs: Vec<&[u8]> = chat_samples.iter().map(Vec::as_slice).collect();
    let struct_refs: Vec<&[u8]> = structured_samples.iter().map(Vec::as_slice).collect();

    // Train dictionaries
    let chat_dict = train_dictionary(&chat_refs, DICT_SIZE)?;
    let struct_dict = train_dictionary(&struct_refs, DICT_SIZE)?;

    // Validate improvement
    let improvement = validate_improvement(&chat_dict, &struct_dict)?;

    if improvement < MIN_IMPROVEMENT_PERCENT {
        info!(
            "Skipping swap: only {:.2}% improvement (need {:.1}%)",
            improvement, MIN_IMPROVEMENT_PERCENT
        );
        return Ok(());
    }

    // Hot-swap dictionaries with new version
    compression::swap_both_dicts(next_version, chat_dict.clone(), struct_dict.clone())?;

    info!(
        "Dictionary v{} trained and swapped: {:.1}% improvement, {} chat bytes, {} structured bytes",
        next_version,
        improvement,
        chat_dict.len(),
        struct_dict.len()
    );

    // Update symlinks for convenience (non-versioned paths point to current)
    #[cfg(unix)]
    {
        let _ = std::fs::remove_file("assets/dict/chat.zdict");
        let _ = symlink(format!("chat.zdict.v{next_version}"), "assets/dict/chat.zdict");
        let _ = std::fs::remove_file("assets/dict/structured.zdict");
        let _ = symlink(format!("structured.zdict.v{next_version}"), "assets/dict/structured.zdict");
    }

    Ok(())
}

/// Load base samples from a file.
fn load_base_samples(path: &str) -> anyhow::Result<Vec<Vec<u8>>> {
    let content = std::fs::read_to_string(path)?;

    let samples: Vec<Vec<u8>> = content
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| {
            // Preserve the full "sender:content" format for chat samples
            // This matches the actual runtime format better
            line.as_bytes().to_vec()
        })
        .collect();

    Ok(samples)
}

/// Validate that new dictionaries provide meaningful improvement.
#[allow(clippy::cast_precision_loss)]
fn validate_improvement(chat_dict: &[u8], struct_dict: &[u8]) -> anyhow::Result<f64> {
    // Test data for validation - realistic chat messages and structured data
    let chat_test_data: [&[u8]; 10] = [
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

    let struct_test_data: [&[u8]; 5] = [
        b"username\x00alice\x00dob\x0019900101\x00terms_accepted\x00true",
        b"username\x00bob\x00dob\x0019850515\x00terms_accepted\x00true",
        b"issuer\x00Google\x00account_name\x00alice@example.com\x00secret\x00JBSWY3DPEHPK3PXP",
        b"contacts\x00id\x00alice:dhtkey123\x00username\x00alice\x00status\x00active",
        b"nav_order\x00TOTP\x00AI\x00Chat\x00Calendar\x00Calls\x00Account",
    ];

    // Get current dictionaries for comparison
    let current_chat = compression::get_dict_bytes(compression::CompressionDomain::Chat, compression::current_version());
    let current_struct = compression::get_dict_bytes(compression::CompressionDomain::Structured, compression::current_version());

    let mut total_improvement = 0.0f64;
    let mut count = 0usize;

    // Test chat compression - create compressors once and reuse
    if let Some(current_dict) = current_chat.as_deref() {
        let mut baseline_compressor = Compressor::with_dictionary(compression::ZSTD_LEVEL, current_dict)?;
        let mut new_compressor = Compressor::with_dictionary(compression::ZSTD_LEVEL, chat_dict)?;

        for data in &chat_test_data {
            let baseline_size = baseline_compressor.compress(data)?.len() as f64;
            let new_size = new_compressor.compress(data)?.len() as f64;

            if baseline_size > 0.0 {
                let improvement = ((baseline_size - new_size) / baseline_size) * 100.0;
                total_improvement += improvement;
                count += 1;
            }
        }
    }

    // Test structured compression - create compressors once and reuse
    if let Some(current_dict) = current_struct.as_deref() {
        let mut baseline_compressor = Compressor::with_dictionary(compression::ZSTD_LEVEL, current_dict)?;
        let mut new_compressor = Compressor::with_dictionary(compression::ZSTD_LEVEL, struct_dict)?;

        for data in &struct_test_data {
            let baseline_size = baseline_compressor.compress(data)?.len() as f64;
            let new_size = new_compressor.compress(data)?.len() as f64;

            if baseline_size > 0.0 {
                let improvement = ((baseline_size - new_size) / baseline_size) * 100.0;
                total_improvement += improvement;
                count += 1;
            }
        }
    }

    Ok(if count > 0 { total_improvement / count as f64 } else { 0.0 })
}

/// Force a training run (for manual trigger from settings).
pub async fn force_train() -> anyhow::Result<()> {
    info!("Force training triggered");

    // Flush pending samples
    sample_collector::flush()?;

    // Load patterns
    let (chat_patterns, structured_patterns) = training_queue::load_all_patterns()?;

    if chat_patterns.word_freq.is_empty() && structured_patterns.word_freq.is_empty() {
        anyhow::bail!("No patterns collected yet");
    }

    // Train
    train_and_swap(&chat_patterns, &structured_patterns)?;

    // Update timestamp and clear
    training_queue::update_training_timestamp().await?;
    training_queue::clear_patterns().await?;

    Ok(())
}

// ── DHT Publishing ────────────────────────────────────────────────────────────

/// Publish new dictionaries to DHT after training.
/// Reads user identity from the USER signal and publishes in a background task.
fn publish_dict_to_dht() {
    let (user_key, keypair, username) = {
        let user_guard = USER.read();
        let Some(user) = user_guard.as_ref() else {
            return;
        };
        if user.dht_key().is_empty() {
            return;
        }
        let Ok(key) = veilid_core::RecordKey::from_str(user.dht_key()) else {
            return;
        };
        let Some(kp) = user.keypair.clone() else {
            return;
        };
        (key, kp, user.username().to_string())
    };

    dioxus::prelude::spawn(async move {
        let Some(secret) = crate::models::user::dht_secret_for_username(&username).await else {
            return;
        };

        if let Err(e) = dict_sync::publish_dict_version(user_key.clone(), keypair.clone(), &secret).await {
            warn!("Failed to publish dict version to DHT: {:?}", e);
            return;
        }
        if let Err(e) = dict_sync::publish_dict_blobs(user_key, keypair, &secret).await {
            warn!("Failed to publish dict blobs to DHT: {:?}", e);
        }
    });
}
