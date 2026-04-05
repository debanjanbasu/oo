//! Training queue for dictionary optimization.
//!
//! Persists collected patterns to `TableDB` and syncs to `DHT` for cross-device
//! learning. Uses `CRDT` merge for conflict-free synchronization.

use std::{collections::{HashMap, HashSet}, iter};

use anyhow::{Context, Result};
use autosurgeon::{Hydrate, Reconcile};

use super::patterns::{ChatPattern, StructuredPattern};
use crate::{
    helpers::{
        async_utils::{now_epoch_millis, now_epoch_secs},
        sync::{
            automerge::reconcile_to_automerge,
            background_errors::report_nonfatal,
        },
        user_ctx::UserCtx,
    },
    veilid::table_store,
};

/// Table name for learned samples.
pub const SAMPLES_TABLE: &str = "oo_learned_samples";

/// Number of columns in the samples table.
pub const SAMPLES_TABLE_COLS: u32 = 3;

/// Column indices.
const COL_CHAT_PATTERNS: u32 = 0;
const COL_STRUCTURED_PATTERNS: u32 = 1;
const COL_METADATA: u32 = 2;

/// Build an identity-scoped storage key.
fn scoped_key(identity_key: &str, suffix: &str) -> Vec<u8> {
    format!("{identity_key}\0{suffix}").into_bytes()
}

#[derive(Debug, Clone)]
struct TrainingKeys {
    chat: Vec<u8>,
    structured: Vec<u8>,
    metadata: Vec<u8>,
}

impl TrainingKeys {
    fn for_account(account_id: &str) -> Self {
        Self {
            chat: scoped_key(account_id, "chat"),
            structured: scoped_key(account_id, "structured"),
            metadata: scoped_key(account_id, "metadata"),
        }
    }

    fn for_current_account() -> Result<Self> {
        let ctx = UserCtx::try_current().context("Not logged in")?;
        Ok(Self::for_account(ctx.account_id.as_ref()))
    }
}

async fn load_column_opt(column: u32, key: &[u8]) -> Result<Option<Vec<u8>>> {
    table_store::load_opt(SAMPLES_TABLE, SAMPLES_TABLE_COLS, column, key).await
}

async fn store_column(column: u32, key: &[u8], bytes: &[u8]) -> Result<()> {
    table_store::store(SAMPLES_TABLE, SAMPLES_TABLE_COLS, column, key, bytes).await
}

async fn delete_column(column: u32, key: &[u8]) -> Result<()> {
    table_store::delete(SAMPLES_TABLE, SAMPLES_TABLE_COLS, column, key).await
}

// ── Models ──────────────────────────────────────────────────────────────────

/// Metadata for the training queue.
#[derive(Debug, Clone, Default)]
struct TrainingMetadata {
    last_training: u64,
}

/// Aggregated patterns ready for training.
#[derive(Debug, Clone, Default, Reconcile, Hydrate)]
pub struct AggregatedPatterns {
    /// Word/n-gram frequencies.
    pub word_freq: HashMap<String, u64>,
    /// Emoji frequencies.
    pub emoji_freq: HashMap<String, u64>,
    /// Templates.
    pub templates: Vec<String>,
    /// Last updated timestamp.
    pub last_updated: u64,
}

// ── Persistence ──────────────────────────────────────────────────────────────

/// Persist collected samples to `TableDB`.
pub async fn persist_samples(chat: &[ChatPattern], structured: &[StructuredPattern]) -> Result<()> {
    if chat.is_empty() && structured.is_empty() {
        return Ok(());
    }

    let keys = TrainingKeys::for_current_account()?;

    // Load existing docs once
    let existing_chat = load_column_opt(COL_CHAT_PATTERNS, &keys.chat).await?.unwrap_or_default();
    let existing_struct = load_column_opt(COL_STRUCTURED_PATTERNS, &keys.structured)
        .await?
        .unwrap_or_default();

    // Hydrate aggregated patterns from loaded docs
    let mut aggregated_chat = if existing_chat.is_empty() {
        AggregatedPatterns::default()
    } else {
        deserialize_patterns(&existing_chat)?
    };
    let mut aggregated_structured = if existing_struct.is_empty() {
        AggregatedPatterns::default()
    } else {
        deserialize_patterns(&existing_struct)?
    };

    // Merge new patterns
    let mut existing_templates: HashSet<String> = aggregated_chat.templates.iter().cloned().collect();
    for pattern in chat {
        merge_chat_pattern(&mut aggregated_chat, pattern, &mut existing_templates);
    }
    for pattern in structured {
        merge_structured_pattern(&mut aggregated_structured, pattern);
    }

    // Update timestamps
    let now = now_epoch_millis();
    aggregated_chat.last_updated = now;
    aggregated_structured.last_updated = now;

    // Serialize and persist — pass existing doc bytes for CRDT merge
    let chat_bytes = serialize_patterns(&aggregated_chat, if existing_chat.is_empty() { None } else { Some(&existing_chat) })?;
    let struct_bytes = serialize_patterns(&aggregated_structured, if existing_struct.is_empty() { None } else { Some(&existing_struct) })?;

    store_column(COL_CHAT_PATTERNS, &keys.chat, &chat_bytes).await?;
    store_column(COL_STRUCTURED_PATTERNS, &keys.structured, &struct_bytes).await?;

    Ok(())
}

/// Load aggregated patterns from `TableDB`.
async fn load_aggregated(column: u32, key: &[u8]) -> Result<AggregatedPatterns> {
    let Some(bytes) = load_column_opt(column, key).await? else {
        return Ok(AggregatedPatterns::default());
    };
    deserialize_patterns(&bytes)
}

/// Get the last training timestamp.
pub async fn get_last_training() -> Result<u64> {
    let keys = TrainingKeys::for_current_account()?;
    let Some(bytes) = load_column_opt(COL_METADATA, &keys.metadata).await? else {
        return Ok(0);
    };
    let metadata = deserialize_metadata(&bytes)?;
    Ok(metadata.last_training)
}

/// Reset after training: update timestamp and clear all patterns in one pass.
pub async fn reset_after_training() -> Result<()> {
    let keys = TrainingKeys::for_current_account()?;

    // Update timestamp
    let metadata = TrainingMetadata {
        last_training: now_epoch_secs(),
    };
    let bytes = serialize_metadata(&metadata);
    store_column(COL_METADATA, &keys.metadata, &bytes).await?;

    // Clear patterns — start fresh doc
    let empty = AggregatedPatterns::default();
    let empty_bytes = serialize_patterns(&empty, None)?;
    store_column(COL_CHAT_PATTERNS, &keys.chat, &empty_bytes).await?;
    store_column(COL_STRUCTURED_PATTERNS, &keys.structured, &empty_bytes).await?;

    Ok(())
}

/// Delete all training data for a given account.
pub async fn delete_all_for_account(account_id: &str) -> Result<()> {
    let keys = TrainingKeys::for_account(account_id);
    if let Err(e) = delete_column(COL_CHAT_PATTERNS, &keys.chat).await {
        report_nonfatal(
            "compression.training_queue",
            "Failed to delete chat patterns during account cleanup",
            e,
        );
    }
    if let Err(e) = delete_column(COL_STRUCTURED_PATTERNS, &keys.structured).await {
        report_nonfatal(
            "compression.training_queue",
            "Failed to delete structured patterns during account cleanup",
            e,
        );
    }
    if let Err(e) = delete_column(COL_METADATA, &keys.metadata).await {
        report_nonfatal(
            "compression.training_queue",
            "Failed to delete training metadata during account cleanup",
            e,
        );
    }
    Ok(())
}

// ── Merge helpers ────────────────────────────────────────────────────────────

/// Merge a chat pattern into aggregated patterns.
fn merge_chat_pattern(
    aggregated: &mut AggregatedPatterns,
    pattern: &ChatPattern,
    existing_templates: &mut HashSet<String>,
) {
    for (word, count) in &pattern.word_freq {
        *aggregated.word_freq.entry(word.clone()).or_default() += count;
    }
    for (emoji, count) in &pattern.emoji_freq {
        *aggregated.emoji_freq.entry(emoji.clone()).or_default() += count;
    }
    for template in &pattern.templates {
        if existing_templates.insert(template.clone()) {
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
//
// AggregatedPatterns uses automerge-only storage (no Cap'n Proto fast-read)
// because training data is loaded infrequently (background task, ~1hr intervals).
// The automerge doc enables proper CRDT merge for cross-device dictionary learning.
// See `learned_samples.capnp` for a Cap'n Proto schema reserved for future optimization.

/// Serialize patterns to bytes, merging with existing doc if available.
fn serialize_patterns(patterns: &AggregatedPatterns, existing: Option<&[u8]>) -> Result<Vec<u8>> {
    reconcile_to_automerge(existing, patterns)
}

/// Deserialize patterns from bytes.
fn deserialize_patterns(bytes: &[u8]) -> Result<AggregatedPatterns> {
    crate::helpers::sync::automerge::from_automerge(bytes)
}

/// Serialize metadata to bytes (simple binary format).
fn serialize_metadata(metadata: &TrainingMetadata) -> Vec<u8> {
    metadata.last_training.to_le_bytes().to_vec()
}

/// Deserialize metadata from bytes.
fn deserialize_metadata(bytes: &[u8]) -> Result<TrainingMetadata> {
    if bytes.len() < 8 {
        anyhow::bail!("metadata too short");
    }
    let last_training = u64::from_le_bytes(bytes[0..8].try_into()?);
    Ok(TrainingMetadata { last_training })
}

// ── Training data generation ─────────────────────────────────────────────────

/// Convert aggregated patterns to training samples for zstd.
#[allow(clippy::cast_possible_truncation)]
pub fn patterns_to_training_samples(aggregated: &AggregatedPatterns) -> Vec<Vec<u8>> {
    let mut samples = Vec::new();

    let mut weighted_words: Vec<_> = aggregated.word_freq.iter().collect();
    weighted_words.sort_by(|a, b| b.1.cmp(a.1));

    for (word, count) in weighted_words.iter().take(5000) {
        let bytes = word.as_bytes().to_vec();
        samples.extend(iter::repeat_n(bytes, (**count as usize).min(10)));
    }

    for (emoji, count) in aggregated.emoji_freq.iter().take(1000) {
        let bytes = emoji.as_bytes().to_vec();
        samples.extend(iter::repeat_n(bytes, (*count as usize).min(5)));
    }

    for template in aggregated.templates.iter().take(500) {
        samples.push(template.as_bytes().to_vec());
    }

    samples
}

/// Load all patterns for training.
pub async fn load_all_patterns() -> Result<(AggregatedPatterns, AggregatedPatterns)> {
    let keys = TrainingKeys::for_current_account()?;
    let chat_task = load_aggregated(COL_CHAT_PATTERNS, &keys.chat);
    let structured_task = load_aggregated(COL_STRUCTURED_PATTERNS, &keys.structured);
    let (chat, structured) = tokio::try_join!(chat_task, structured_task)?;
    Ok((chat, structured))
}
