//! Training queue for dictionary optimization.
//!
//! Persists collected patterns to `TableDB` and syncs to `DHT` for cross-device
//! learning. Uses `CRDT` merge for conflict-free synchronization.

use std::collections::HashMap;

use anyhow::Result;
use autosurgeon::{Hydrate, Reconcile};
use dioxus::logger::tracing::info;

use super::pattern_extractor::{ChatPattern, StructuredPattern};
use crate::{
    helpers::{async_utils::now_epoch_millis, automerge::reconcile_to_automerge},
    veilid::table_store,
};

/// Table name for learned samples.
const SAMPLES_TABLE: &str = "oo_learned_samples";

/// Number of columns in the samples table.
const SAMPLES_TABLE_COLS: u32 = 3;

/// Column indices.
const COL_CHAT_PATTERNS: u32 = 0;
const COL_STRUCTURED_PATTERNS: u32 = 1;
const COL_METADATA: u32 = 2;

/// Key for metadata entry.
const KEY_METADATA: &[u8] = b"metadata";

/// Key for chat patterns entry.
const KEY_CHAT: &[u8] = b"chat";

/// Key for structured patterns entry.
const KEY_STRUCTURED: &[u8] = b"structured";

// ── Models ──────────────────────────────────────────────────────────────────

/// Metadata for the training queue.
#[derive(Debug, Clone, Default)]
struct TrainingMetadata {
    last_training: u64,
    total_samples: u64,
}

/// Aggregated patterns ready for training.
#[derive(Debug, Clone, Default, Reconcile, Hydrate)]
pub struct AggregatedPatterns {
    /// Word/n-gram frequencies.
    pub word_freq: HashMap<String, u64>,
    /// Emoji frequencies.
    pub emoji_freq: HashMap<String, u64>,
    /// Type frequencies.
    pub type_freq: HashMap<String, u64>,
    /// Templates.
    pub templates: Vec<String>,
    /// Last updated timestamp.
    pub last_updated: u64,
}

// ── Persistence ──────────────────────────────────────────────────────────────

/// Persist collected samples to `TableDB`.
pub fn persist_samples(chat: &[ChatPattern], structured: &[StructuredPattern]) -> Result<()> {
    if chat.is_empty() && structured.is_empty() {
        return Ok(());
    }

    // Load existing patterns
    let mut aggregated_chat = load_aggregated(COL_CHAT_PATTERNS, KEY_CHAT)?;
    let mut aggregated_structured = load_aggregated(COL_STRUCTURED_PATTERNS, KEY_STRUCTURED)?;

    // Merge new patterns
    for pattern in chat {
        merge_chat_pattern(&mut aggregated_chat, pattern);
    }
    for pattern in structured {
        merge_structured_pattern(&mut aggregated_structured, pattern);
    }

    // Update timestamps
    aggregated_chat.last_updated = now_epoch_millis();
    aggregated_structured.last_updated = now_epoch_millis();

    // Serialize and persist
    let chat_bytes = serialize_patterns(&aggregated_chat)?;
    let struct_bytes = serialize_patterns(&aggregated_structured)?;

    // Use blocking write since this is called from sample_collector::flush
    tokio::task::block_in_place(|| {
        tokio::runtime::Handle::current().block_on(async {
            table_store::store(SAMPLES_TABLE, SAMPLES_TABLE_COLS, COL_CHAT_PATTERNS, KEY_CHAT, &chat_bytes).await?;
            table_store::store(SAMPLES_TABLE, SAMPLES_TABLE_COLS, COL_STRUCTURED_PATTERNS, KEY_STRUCTURED, &struct_bytes).await?;
            Ok::<(), anyhow::Error>(())
        })
    })?;

    info!(
        "Persisted {} chat patterns, {} structured patterns",
        chat.len(),
        structured.len()
    );

    Ok(())
}

/// Load aggregated patterns from `TableDB`.
fn load_aggregated(column: u32, key: &[u8]) -> Result<AggregatedPatterns> {
    tokio::task::block_in_place(|| {
        tokio::runtime::Handle::current().block_on(async {
            let Some(bytes) = table_store::load_opt(SAMPLES_TABLE, SAMPLES_TABLE_COLS, column, key).await? else {
                return Ok(AggregatedPatterns::default());
            };
            deserialize_patterns(&bytes)
        })
    })
}

/// Update the last training timestamp.
pub async fn update_training_timestamp() -> Result<()> {
    let metadata = TrainingMetadata {
        last_training: now_epoch_millis(),
        total_samples: 0, // Reset after training
    };
    let bytes = serialize_metadata(&metadata);
    table_store::store(SAMPLES_TABLE, SAMPLES_TABLE_COLS, COL_METADATA, KEY_METADATA, &bytes).await?;
    Ok(())
}

/// Get the last training timestamp.
pub async fn get_last_training() -> Result<u64> {
    let Some(bytes) = table_store::load_opt(SAMPLES_TABLE, SAMPLES_TABLE_COLS, COL_METADATA, KEY_METADATA).await? else {
        return Ok(0);
    };
    let metadata = deserialize_metadata(&bytes)?;
    Ok(metadata.last_training)
}

/// Get total sample count for training decision.
pub fn get_sample_count() -> Result<(usize, usize)> {
    let chat = load_aggregated(COL_CHAT_PATTERNS, KEY_CHAT)?;
    let structured = load_aggregated(COL_STRUCTURED_PATTERNS, KEY_STRUCTURED)?;
    Ok((chat.word_freq.len() + chat.emoji_freq.len(), structured.templates.len()))
}

// ── Merge helpers ────────────────────────────────────────────────────────────

/// Merge a chat pattern into aggregated patterns.
fn merge_chat_pattern(aggregated: &mut AggregatedPatterns, pattern: &ChatPattern) {
    // Merge word frequencies
    for (word, count) in &pattern.word_freq {
        *aggregated.word_freq.entry(word.clone()).or_default() += count;
    }

    // Merge emoji frequencies
    for (emoji, count) in &pattern.emoji_freq {
        *aggregated.emoji_freq.entry(emoji.clone()).or_default() += count;
    }

    // Merge type frequencies
    for (msg_type, count) in &pattern.type_freq {
        *aggregated.type_freq.entry(msg_type.clone()).or_default() += count;
    }

    // Merge templates (dedupe)
    for template in &pattern.templates {
        if !aggregated.templates.contains(template) {
            aggregated.templates.push(template.clone());
        }
    }
}

/// Merge a structured pattern into aggregated patterns.
fn merge_structured_pattern(aggregated: &mut AggregatedPatterns, pattern: &StructuredPattern) {
    let template_key = format!("template:{}", pattern.template);
    *aggregated.word_freq.entry(template_key).or_default() += 1;

    for key in &pattern.keys {
        let key_entry = format!("key:{key}");
        *aggregated.word_freq.entry(key_entry).or_default() += 1;
    }
}

// ── Serialization ────────────────────────────────────────────────────────────

/// Serialize patterns to bytes.
fn serialize_patterns(patterns: &AggregatedPatterns) -> Result<Vec<u8>> {
    // Use automerge for CRDT-compatible serialization
    reconcile_to_automerge(None, patterns)
}

/// Deserialize patterns from bytes.
fn deserialize_patterns(bytes: &[u8]) -> Result<AggregatedPatterns> {
    crate::helpers::automerge::from_automerge(bytes)
}

/// Serialize metadata to bytes (simple binary format).
fn serialize_metadata(metadata: &TrainingMetadata) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(16);
    bytes.extend_from_slice(&metadata.last_training.to_le_bytes());
    bytes.extend_from_slice(&metadata.total_samples.to_le_bytes());
    bytes
}

/// Deserialize metadata from bytes.
fn deserialize_metadata(bytes: &[u8]) -> Result<TrainingMetadata> {
    if bytes.len() < 16 {
        anyhow::bail!("metadata too short");
    }
    let last_training = u64::from_le_bytes(bytes[0..8].try_into()?);
    let total_samples = u64::from_le_bytes(bytes[8..16].try_into()?);
    Ok(TrainingMetadata {
        last_training,
        total_samples,
    })
}

// ── Training data generation ─────────────────────────────────────────────────

/// Convert aggregated patterns to training samples for zstd.
#[allow(clippy::cast_possible_truncation)]
pub fn patterns_to_training_samples(aggregated: &AggregatedPatterns) -> Vec<Vec<u8>> {
    let mut samples = Vec::new();

    // Add word/n-gram samples with frequency weighting
    let mut weighted_words: Vec<_> = aggregated.word_freq.iter().collect();
    weighted_words.sort_by(|a, b| b.1.cmp(a.1)); // Sort by frequency descending

    for (word, count) in weighted_words.iter().take(5000) {
        // Add the word itself
        samples.push(word.as_bytes().to_vec());

        // Add frequency-weighted repetitions for common words
        let count_val: u64 = **count;
        let repetitions = if count_val > 10 { 10 } else { count_val as usize };
        for _ in 0..repetitions {
            samples.push(word.as_bytes().to_vec());
        }
    }

    // Add emoji samples
    for (emoji, count) in aggregated.emoji_freq.iter().take(1000) {
        samples.push(emoji.as_bytes().to_vec());
        let count_val: u64 = *count;
        let repetitions = if count_val > 5 { 5 } else { count_val as usize };
        for _ in 0..repetitions {
            samples.push(emoji.as_bytes().to_vec());
        }
    }

    // Add template samples
    for template in aggregated.templates.iter().take(500) {
        samples.push(template.as_bytes().to_vec());
    }

    samples
}

/// Load all patterns for training.
pub fn load_all_patterns() -> Result<(AggregatedPatterns, AggregatedPatterns)> {
    let chat = load_aggregated(COL_CHAT_PATTERNS, KEY_CHAT)?;
    let structured = load_aggregated(COL_STRUCTURED_PATTERNS, KEY_STRUCTURED)?;
    Ok((chat, structured))
}

/// Clear all collected patterns after training.
pub async fn clear_patterns() -> Result<()> {
    let empty = AggregatedPatterns::default();
    let bytes = serialize_patterns(&empty)?;
    table_store::store(SAMPLES_TABLE, SAMPLES_TABLE_COLS, COL_CHAT_PATTERNS, KEY_CHAT, &bytes).await?;
    table_store::store(SAMPLES_TABLE, SAMPLES_TABLE_COLS, COL_STRUCTURED_PATTERNS, KEY_STRUCTURED, &bytes).await?;
    info!("Cleared collected patterns after training");
    Ok(())
}
