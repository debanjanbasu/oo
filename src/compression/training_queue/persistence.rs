//! Table store persistence for training queue data.

use std::collections::HashSet;

use anyhow::Result;

use super::{
    AggregatedPatterns, COL_CHAT_PATTERNS, COL_METADATA, COL_STRUCTURED_PATTERNS, SAMPLES_TABLE,
    SAMPLES_TABLE_COLS, TrainingKeys, TrainingMetadata,
    patterns::{merge_chat_pattern, merge_structured_pattern},
    serialization::{
        deserialize_chat_patterns, deserialize_metadata, deserialize_structured_patterns,
        serialize_chat_patterns, serialize_metadata, serialize_structured_patterns,
    },
};
use crate::{
    compression::patterns::{ChatPattern, StructuredPattern},
    helpers::async_utils::{now_epoch_millis, now_epoch_secs},
    storage::background_errors::report_nonfatal,
    storage::migration::{enqueue_stale_rewrite, migrate_and_unpack},
    veilid::table_store,
};

const CHAT_PATTERNS_TYPE_NAME: &str = "LearnedSamples.ChatPatterns";
const STRUCTURED_PATTERNS_TYPE_NAME: &str = "LearnedSamples.StructuredPatterns";
const TRAINING_METADATA_TYPE_NAME: &str = "LearnedSamples.TrainingMetadata";

const CHAT_PATTERNS_SCHEMA_VERSION: u32 = 1;
const STRUCTURED_PATTERNS_SCHEMA_VERSION: u32 = 1;
const TRAINING_METADATA_SCHEMA_VERSION: u32 = 1;

async fn load_column_opt(column: u32, key: &[u8]) -> Result<Option<Vec<u8>>> {
    table_store::load_opt(SAMPLES_TABLE, SAMPLES_TABLE_COLS, column, key)
        .await
        .map(|opt| opt.map(|b| b.to_vec()))
}

async fn store_column(column: u32, key: &[u8], bytes: &[u8]) -> Result<()> {
    table_store::store(SAMPLES_TABLE, SAMPLES_TABLE_COLS, column, key, bytes).await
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

pub(super) async fn load_chat_patterns(key: &[u8]) -> Result<AggregatedPatterns> {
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

pub(super) async fn load_structured_patterns(key: &[u8]) -> Result<AggregatedPatterns> {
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

pub(super) async fn load_training_metadata(key: &[u8]) -> Result<TrainingMetadata> {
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
        if let Err(e) = table_store::delete(
            SAMPLES_TABLE,
            SAMPLES_TABLE_COLS,
            column,
            key_for_column(&keys, column),
        )
        .await
        {
            report_nonfatal(
                "compression.training_queue",
                "Failed to delete training column during account cleanup",
                format!("{}: {e}", column_cleanup_label(column)),
            );
        }
    }
    Ok(())
}

/// Load all patterns for training.
pub async fn load_all_patterns() -> Result<(AggregatedPatterns, AggregatedPatterns)> {
    let keys = TrainingKeys::for_current_account()?;
    let chat_task = load_chat_patterns(key_for_column(&keys, COL_CHAT_PATTERNS));
    let structured_task = load_structured_patterns(key_for_column(&keys, COL_STRUCTURED_PATTERNS));
    let (chat, structured) = tokio::try_join!(chat_task, structured_task)?;
    Ok((chat, structured))
}
