//! Training queue for dictionary optimization.
//!
//! Persists collected pattern aggregates in `TableDB` using Cap'n Proto schemas.

use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result};

use super::patterns::{ChatPattern, StructuredPattern};
use crate::{
    helpers::{
        async_utils::{now_epoch_millis, now_epoch_secs},
        capnp::{pack, unpack},
        migration::{enqueue_stale_rewrite, migrate_and_unpack},
        sync::background_errors::report_nonfatal,
    },
    models::generated::learned_samples_capnp,
    user::ctx::UserCtx,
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

const CHAT_PATTERNS_SCHEMA_VERSION: u32 = 1;
const CHAT_PATTERNS_TYPE_NAME: &str = "LearnedSamples.ChatPatterns";
const STRUCTURED_PATTERNS_SCHEMA_VERSION: u32 = 1;
const STRUCTURED_PATTERNS_TYPE_NAME: &str = "LearnedSamples.StructuredPatterns";
const TRAINING_METADATA_SCHEMA_VERSION: u32 = 1;
const TRAINING_METADATA_TYPE_NAME: &str = "LearnedSamples.TrainingMetadata";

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

fn key_for_column(keys: &TrainingKeys, column: u32) -> &[u8] {
    if column == COL_STRUCTURED_PATTERNS {
        return &keys.structured;
    }
    if column == COL_METADATA {
        return &keys.metadata;
    }
    &keys.chat
}

const fn column_cleanup_label(column: u32) -> &'static str {
    match column {
        COL_CHAT_PATTERNS => "chat patterns",
        COL_STRUCTURED_PATTERNS => "structured patterns",
        COL_METADATA => "training metadata",
        _ => "unknown training column",
    }
}

// ── Models ──────────────────────────────────────────────────────────────────

/// Metadata for the training queue.
#[derive(Debug, Clone, Default)]
struct TrainingMetadata {
    last_training: u64,
}

/// Aggregated patterns ready for training.
#[derive(Debug, Clone, Default)]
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

// ── Cap'n Proto serialization ───────────────────────────────────────────────

fn sorted_freq_entries(map: &HashMap<String, u64>) -> Vec<(&String, &u64)> {
    let mut entries: Vec<_> = map.iter().collect();
    entries.sort_unstable_by(|a, b| a.0.cmp(b.0));
    entries
}

fn serialize_chat_patterns(patterns: &AggregatedPatterns) -> Result<Vec<u8>> {
    let word_entries = sorted_freq_entries(&patterns.word_freq);
    let word_len =
        u32::try_from(word_entries.len()).context("chat word frequency entry count exceeds u32")?;
    let templates_len =
        u32::try_from(patterns.templates.len()).context("chat template count exceeds u32")?;
    let emoji_entries = sorted_freq_entries(&patterns.emoji_freq);
    let emoji_len = u32::try_from(emoji_entries.len())
        .context("chat emoji frequency entry count exceeds u32")?;

    pack::<learned_samples_capnp::ChatPatterns>(|mut root| {
        root.schema_version().set(CHAT_PATTERNS_SCHEMA_VERSION);
        root.last_updated().set(patterns.last_updated);

        let mut words = root.word_freq().init(word_len);
        for (index, (key, count)) in (0..word_len).zip(word_entries.iter()) {
            let mut entry = words.at(index).get();
            entry.key().set_str(key);
            entry.count().set(**count);
        }

        let mut templates = root.templates().init(templates_len);
        for (index, template) in (0..templates_len).zip(patterns.templates.iter()) {
            templates.at(index).set_str(template);
        }

        let mut emojis = root.emoji_freq().init(emoji_len);
        for (index, (key, count)) in (0..emoji_len).zip(emoji_entries.iter()) {
            let mut entry = emojis.at(index).get();
            entry.key().set_str(key);
            entry.count().set(**count);
        }

        root.type_freq().init(0);
    })
}

fn deserialize_chat_patterns(bytes: &[u8]) -> Result<(AggregatedPatterns, u32)> {
    unpack::<learned_samples_capnp::ChatPatterns, _>(bytes, |root| {
        let words = root.word_freq().get();
        let mut word_freq = HashMap::with_capacity(words.len() as usize);
        for i in 0..words.len() {
            let entry = words.at(i);
            word_freq.insert(entry.key().get().as_str()?.to_string(), entry.count());
        }

        let templates_reader = root.templates().get();
        let mut templates = Vec::with_capacity(templates_reader.len() as usize);
        for i in 0..templates_reader.len() {
            templates.push(templates_reader.at(i).get().as_str()?.to_string());
        }

        let emojis = root.emoji_freq().get();
        let mut emoji_freq = HashMap::with_capacity(emojis.len() as usize);
        for i in 0..emojis.len() {
            let entry = emojis.at(i);
            emoji_freq.insert(entry.key().get().as_str()?.to_string(), entry.count());
        }

        Ok((
            AggregatedPatterns {
                word_freq,
                emoji_freq,
                templates,
                last_updated: root.last_updated(),
            },
            root.schema_version(),
        ))
    })
}

fn split_structured_freq(
    words: &HashMap<String, u64>,
) -> (HashMap<String, u64>, HashMap<String, u64>) {
    let mut template_freq = HashMap::new();
    let mut key_freq = HashMap::new();

    for (entry, count) in words {
        if let Some(template) = entry.strip_prefix("template:") {
            *template_freq.entry(template.to_string()).or_default() += count;
        } else if let Some(key) = entry.strip_prefix("key:") {
            *key_freq.entry(key.to_string()).or_default() += count;
        } else {
            *template_freq.entry(entry.clone()).or_default() += count;
        }
    }

    (template_freq, key_freq)
}

fn serialize_structured_patterns(patterns: &AggregatedPatterns) -> Result<Vec<u8>> {
    let (template_freq, key_freq) = split_structured_freq(&patterns.word_freq);
    let template_entries = sorted_freq_entries(&template_freq);
    let template_len = u32::try_from(template_entries.len())
        .context("structured template frequency entry count exceeds u32")?;
    let key_entries = sorted_freq_entries(&key_freq);
    let key_len = u32::try_from(key_entries.len())
        .context("structured key frequency entry count exceeds u32")?;

    pack::<learned_samples_capnp::StructuredPatterns>(|mut root| {
        root.schema_version()
            .set(STRUCTURED_PATTERNS_SCHEMA_VERSION);
        root.last_updated().set(patterns.last_updated);

        let mut templates = root.template_freq().init(template_len);
        for (index, (key, count)) in (0..template_len).zip(template_entries.iter()) {
            let mut entry = templates.at(index).get();
            entry.key().set_str(key);
            entry.count().set(**count);
        }

        let mut keys = root.key_freq().init(key_len);
        for (index, (key, count)) in (0..key_len).zip(key_entries.iter()) {
            let mut entry = keys.at(index).get();
            entry.key().set_str(key);
            entry.count().set(**count);
        }
    })
}

fn deserialize_structured_patterns(bytes: &[u8]) -> Result<(AggregatedPatterns, u32)> {
    unpack::<learned_samples_capnp::StructuredPatterns, _>(bytes, |root| {
        let templates = root.template_freq().get();
        let keys = root.key_freq().get();
        let mut word_freq = HashMap::with_capacity((templates.len() + keys.len()) as usize);

        for i in 0..templates.len() {
            let entry = templates.at(i);
            let key = entry.key().get().as_str()?.to_string();
            word_freq.insert(format!("template:{key}"), entry.count());
        }
        for i in 0..keys.len() {
            let entry = keys.at(i);
            let key = entry.key().get().as_str()?.to_string();
            word_freq.insert(format!("key:{key}"), entry.count());
        }

        Ok((
            AggregatedPatterns {
                word_freq,
                emoji_freq: HashMap::new(),
                templates: Vec::new(),
                last_updated: root.last_updated(),
            },
            root.schema_version(),
        ))
    })
}

fn serialize_metadata(metadata: &TrainingMetadata) -> Result<Vec<u8>> {
    pack::<learned_samples_capnp::TrainingMetadata>(|mut root| {
        root.schema_version().set(TRAINING_METADATA_SCHEMA_VERSION);
        root.last_training().set(metadata.last_training);
    })
}

fn deserialize_metadata(bytes: &[u8]) -> Result<(TrainingMetadata, u32)> {
    unpack::<learned_samples_capnp::TrainingMetadata, _>(bytes, |root| {
        Ok((
            TrainingMetadata {
                last_training: root.last_training(),
            },
            root.schema_version(),
        ))
    })
}

async fn load_chat_patterns(key: &[u8]) -> Result<AggregatedPatterns> {
    let Some(bytes) = load_column_opt(COL_CHAT_PATTERNS, key).await? else {
        return Ok(AggregatedPatterns::default());
    };

    let (patterns, version) = migrate_and_unpack(
        CHAT_PATTERNS_TYPE_NAME,
        CHAT_PATTERNS_SCHEMA_VERSION,
        &bytes,
        deserialize_chat_patterns,
    )?;
    if version < CHAT_PATTERNS_SCHEMA_VERSION {
        enqueue_stale_rewrite(
            SAMPLES_TABLE,
            SAMPLES_TABLE_COLS,
            COL_CHAT_PATTERNS,
            key.to_vec(),
            serialize_chat_patterns(&patterns)?,
            CHAT_PATTERNS_TYPE_NAME,
        );
    }
    Ok(patterns)
}

async fn load_structured_patterns(key: &[u8]) -> Result<AggregatedPatterns> {
    let Some(bytes) = load_column_opt(COL_STRUCTURED_PATTERNS, key).await? else {
        return Ok(AggregatedPatterns::default());
    };

    let (patterns, version) = migrate_and_unpack(
        STRUCTURED_PATTERNS_TYPE_NAME,
        STRUCTURED_PATTERNS_SCHEMA_VERSION,
        &bytes,
        deserialize_structured_patterns,
    )?;
    if version < STRUCTURED_PATTERNS_SCHEMA_VERSION {
        enqueue_stale_rewrite(
            SAMPLES_TABLE,
            SAMPLES_TABLE_COLS,
            COL_STRUCTURED_PATTERNS,
            key.to_vec(),
            serialize_structured_patterns(&patterns)?,
            STRUCTURED_PATTERNS_TYPE_NAME,
        );
    }
    Ok(patterns)
}

async fn load_training_metadata(key: &[u8]) -> Result<TrainingMetadata> {
    let Some(bytes) = load_column_opt(COL_METADATA, key).await? else {
        return Ok(TrainingMetadata::default());
    };

    let (metadata, version) = migrate_and_unpack(
        TRAINING_METADATA_TYPE_NAME,
        TRAINING_METADATA_SCHEMA_VERSION,
        &bytes,
        deserialize_metadata,
    )?;
    if version < TRAINING_METADATA_SCHEMA_VERSION {
        enqueue_stale_rewrite(
            SAMPLES_TABLE,
            SAMPLES_TABLE_COLS,
            COL_METADATA,
            key.to_vec(),
            serialize_metadata(&metadata)?,
            TRAINING_METADATA_TYPE_NAME,
        );
    }
    Ok(metadata)
}

// ── Persistence ──────────────────────────────────────────────────────────────

/// Persist collected samples to `TableDB`.
pub async fn persist_samples(chat: &[ChatPattern], structured: &[StructuredPattern]) -> Result<()> {
    if chat.is_empty() && structured.is_empty() {
        return Ok(());
    }

    let keys = TrainingKeys::for_current_account()?;
    let mut aggregated_chat = load_chat_patterns(key_for_column(&keys, COL_CHAT_PATTERNS)).await?;
    let mut aggregated_structured =
        load_structured_patterns(key_for_column(&keys, COL_STRUCTURED_PATTERNS)).await?;

    // Merge new patterns
    let mut existing_templates: HashSet<String> =
        aggregated_chat.templates.iter().cloned().collect();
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

    let chat_bytes = serialize_chat_patterns(&aggregated_chat)?;
    let struct_bytes = serialize_structured_patterns(&aggregated_structured)?;
    store_column(
        COL_CHAT_PATTERNS,
        key_for_column(&keys, COL_CHAT_PATTERNS),
        &chat_bytes,
    )
    .await?;
    store_column(
        COL_STRUCTURED_PATTERNS,
        key_for_column(&keys, COL_STRUCTURED_PATTERNS),
        &struct_bytes,
    )
    .await?;

    Ok(())
}

/// Get the last training timestamp.
pub async fn get_last_training() -> Result<u64> {
    let keys = TrainingKeys::for_current_account()?;
    Ok(load_training_metadata(key_for_column(&keys, COL_METADATA))
        .await?
        .last_training)
}

/// Reset after training: update timestamp and clear all patterns in one pass.
pub async fn reset_after_training() -> Result<()> {
    let keys = TrainingKeys::for_current_account()?;

    // Update timestamp
    let metadata = TrainingMetadata {
        last_training: now_epoch_secs(),
    };
    let bytes = serialize_metadata(&metadata)?;
    store_column(COL_METADATA, key_for_column(&keys, COL_METADATA), &bytes).await?;

    // Clear patterns
    let empty = AggregatedPatterns::default();
    let empty_chat = serialize_chat_patterns(&empty)?;
    let empty_structured = serialize_structured_patterns(&empty)?;
    store_column(
        COL_CHAT_PATTERNS,
        key_for_column(&keys, COL_CHAT_PATTERNS),
        &empty_chat,
    )
    .await?;
    store_column(
        COL_STRUCTURED_PATTERNS,
        key_for_column(&keys, COL_STRUCTURED_PATTERNS),
        &empty_structured,
    )
    .await?;

    Ok(())
}

/// Delete all training data for a given account.
pub async fn delete_all_for_account(account_id: &str) -> Result<()> {
    let keys = TrainingKeys::for_account(account_id);
    for column in [COL_CHAT_PATTERNS, COL_STRUCTURED_PATTERNS, COL_METADATA] {
        if let Err(e) = delete_column(column, key_for_column(&keys, column)).await {
            report_nonfatal(
                "compression.training_queue",
                "Failed to delete training column during account cleanup",
                format!("{}: {e}", column_cleanup_label(column)),
            );
        }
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

// ── Training data generation ─────────────────────────────────────────────────

#[allow(clippy::cast_possible_truncation)]
fn capped_repetitions(count: u64, cap: usize) -> usize {
    usize::try_from(count).unwrap_or(usize::MAX).min(cap)
}

fn estimate_sample_capacity(
    aggregated: &AggregatedPatterns,
    weighted_words: &[(&String, &u64)],
) -> usize {
    let word_slots: usize = weighted_words
        .iter()
        .take(5000)
        .map(|(_, count)| capped_repetitions(**count, 10))
        .sum();
    let emoji_slots: usize = aggregated
        .emoji_freq
        .values()
        .take(1000)
        .map(|count| capped_repetitions(*count, 5))
        .sum();
    word_slots
        .saturating_add(emoji_slots)
        .saturating_add(aggregated.templates.len().min(500))
}

/// Convert aggregated patterns to training samples for zstd.
pub fn patterns_to_training_samples(aggregated: &AggregatedPatterns) -> Vec<Vec<u8>> {
    let mut weighted_words: Vec<_> = aggregated.word_freq.iter().collect();
    weighted_words.sort_by(|a, b| b.1.cmp(a.1));

    let mut samples = Vec::with_capacity(estimate_sample_capacity(aggregated, &weighted_words));

    for (word, count) in weighted_words.iter().take(5000) {
        for _ in 0..capped_repetitions(**count, 10) {
            samples.push(word.as_bytes().to_vec());
        }
    }

    for (emoji, count) in aggregated.emoji_freq.iter().take(1000) {
        for _ in 0..capped_repetitions(*count, 5) {
            samples.push(emoji.as_bytes().to_vec());
        }
    }

    for template in aggregated.templates.iter().take(500) {
        samples.push(template.as_bytes().to_vec());
    }

    samples
}

/// Load all patterns for training.
pub async fn load_all_patterns() -> Result<(AggregatedPatterns, AggregatedPatterns)> {
    let keys = TrainingKeys::for_current_account()?;
    let chat_task = load_chat_patterns(key_for_column(&keys, COL_CHAT_PATTERNS));
    let structured_task = load_structured_patterns(key_for_column(&keys, COL_STRUCTURED_PATTERNS));
    let (chat, structured) = tokio::try_join!(chat_task, structured_task)?;
    Ok((chat, structured))
}
