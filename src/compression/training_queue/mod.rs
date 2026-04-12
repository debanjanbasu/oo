//! Training queue for dictionary optimization.
//!
//! Persists collected pattern aggregates in `TableDB` using Cap'n Proto schemas.

mod patterns;
mod persistence;
mod serialization;

use std::collections::HashMap;

use anyhow::{Context, Result};

use crate::user::ctx::UserCtx;

pub use self::{
    patterns::patterns_to_training_samples,
    persistence::{
        delete_all_for_account, get_last_training, load_all_patterns, persist_samples,
        reset_after_training,
    },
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
const STRUCTURED_PATTERNS_SCHEMA_VERSION: u32 = 1;
const TRAINING_METADATA_SCHEMA_VERSION: u32 = 1;

/// Build an identity-scoped storage key.
fn scoped_key(identity_key: &str, suffix: &str) -> Vec<u8> {
    format!("{identity_key}\0{suffix}").into_bytes()
}

#[derive(Debug, Clone)]
pub(super) struct TrainingKeys {
    chat: Vec<u8>,
    structured: Vec<u8>,
    metadata: Vec<u8>,
}

impl TrainingKeys {
    pub(super) fn for_account(account_id: &str) -> Self {
        Self {
            chat: scoped_key(account_id, "chat"),
            structured: scoped_key(account_id, "structured"),
            metadata: scoped_key(account_id, "metadata"),
        }
    }

    pub(super) fn for_current_account() -> Result<Self> {
        let ctx = UserCtx::try_current().context("Not logged in")?;
        Ok(Self::for_account(ctx.account_id.as_ref()))
    }
}

/// Metadata for the training queue.
#[derive(Debug, Clone, Default)]
pub(super) struct TrainingMetadata {
    pub(super) last_training: u64,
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
