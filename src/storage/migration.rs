//! Schema versioning and migration infrastructure.
//!
//! Cap'n Proto handles non-breaking changes (add/remove fields) natively via
//! default values and ignored unknown ordinals. The migration registry exists
//! for breaking changes (type changes, ordinal reuse) where data transformation
//! is required.
//!
//! Each schema embeds a `schemaVersion` field (default 1). On read, bytes flow
//! through [`migrate_and_unpack`], which:
//! - applies any registered breaking migration chain, and
//! - validates that stored version is not newer than current code.
//!   When an older non-breaking version is loaded, callers may queue a stale
//!   rewrite to drop deprecated bytes.

use std::{
    borrow::Cow,
    collections::HashMap,
    sync::{LazyLock, OnceLock},
};

use anyhow::{Result, anyhow};
use tokio::sync::mpsc;

use crate::{
    helpers::spawn,
    storage::background_errors::report_nonfatal,
    veilid::table_store,
};

/// Migration function type: transforms old Cap'n Proto bytes to new bytes.
pub type MigrationFn = fn(&[u8]) -> Result<Vec<u8>>;

/// Migration key: (`type_name`, `from_version`, `to_version`).
type MigrationKey = (&'static str, u32, u32);

/// Global migration registry initialized at startup.
pub static MIGRATION_REGISTRY: LazyLock<MigrationRegistry> = LazyLock::new(|| {
    let mut registry = MigrationRegistry::new();
    register_migrations(&mut registry);
    registry
});

struct RewriteJob {
    table: String,
    cols: u32,
    col: u32,
    key: Vec<u8>,
    bytes: Vec<u8>,
    type_name: &'static str,
}

static REWRITE_QUEUE: OnceLock<mpsc::UnboundedSender<RewriteJob>> = OnceLock::new();

fn rewrite_queue() -> &'static mpsc::UnboundedSender<RewriteJob> {
    REWRITE_QUEUE.get_or_init(|| {
        let (tx, mut rx) = mpsc::unbounded_channel::<RewriteJob>();
        spawn(async move {
            while let Some(job) = rx.recv().await {
                if let Err(e) =
                    table_store::store(&job.table, job.cols, job.col, &job.key, &job.bytes).await
                {
                    report_nonfatal(
                        "helpers.migration",
                        "Queued stale rewrite failed",
                        format!("{} ({}:{}): {e}", job.type_name, job.table, job.col),
                    );
                }
            }
        });
        tx
    })
}

pub fn enqueue_stale_rewrite(
    table: impl Into<String>,
    cols: u32,
    col: u32,
    key: Vec<u8>,
    bytes: Vec<u8>,
    type_name: &'static str,
) {
    if let Err(e) = rewrite_queue().send(RewriteJob {
        table: table.into(),
        cols,
        col,
        key,
        bytes,
        type_name,
    }) {
        report_nonfatal(
            "helpers.migration",
            "Failed to enqueue stale rewrite",
            format!("{type_name}: {e}"),
        );
    }
}

pub fn migrate_and_unpack<T>(
    type_name: &'static str,
    current_version: u32,
    bytes: &[u8],
    unpack: impl Fn(&[u8]) -> Result<(T, u32)>,
) -> Result<(T, u32)> {
    let data_bytes = MIGRATION_REGISTRY
        .maybe_migrate(type_name, current_version, bytes, |b| Ok(unpack(b)?.1))?;
    let (value, version) = unpack(data_bytes.as_ref())?;
    if version > current_version {
        return Err(anyhow!("Unsupported {type_name} schema version: {version}"));
    }
    Ok((value, version))
}

/// Central registry for breaking schema migrations.
///
/// Non-breaking changes (add/remove fields) don't need registration —
/// Cap'n Proto handles them via default values and ignored ordinals.
pub struct MigrationRegistry {
    /// Breaking migrations: `(type, from, to)` -> `migration_fn`.
    migrations: HashMap<MigrationKey, MigrationFn>,
}

impl MigrationRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self {
            migrations: HashMap::new(),
        }
    }

    /// Returns `true` if any breaking migrations are registered for `type_name`
    /// in the range `[from_version, to_version)` (step-wise: checks each
    /// `v → v+1` step from `from_version` up to but not including `to_version`).
    #[must_use]
    pub fn has_breaking_migrations(
        &self,
        type_name: &str,
        from_version: u32,
        to_version: u32,
    ) -> bool {
        (from_version..to_version).any(|v| self.migrations.contains_key(&(type_name, v, v + 1)))
    }

    /// Conditionally applies breaking migrations to raw bytes.
    ///
    /// 1. Checks whether any breaking migrations exist in `[1, current_version)`.
    /// 2. If so, calls `peek_version` to read the embedded version from the bytes.
    /// 3. Runs the migration chain if the data version is stale.
    /// 4. Returns the (possibly migrated) bytes, ready for deserialization.
    ///
    /// # Errors
    ///
    /// Returns an error if `peek_version` or a registered migration function fails.
    pub fn maybe_migrate<'a>(
        &self,
        type_name: &str,
        current_version: u32,
        bytes: &'a [u8],
        peek_version: impl FnOnce(&[u8]) -> Result<u32>,
    ) -> Result<Cow<'a, [u8]>> {
        // Fast path: no breaking migrations registered at all for this type.
        if !self.has_breaking_migrations(type_name, 1, current_version) {
            return Ok(Cow::Borrowed(bytes));
        }

        let version = peek_version(bytes)?;
        if version < current_version
            && self.has_breaking_migrations(type_name, version, current_version)
        {
            Ok(self
                .migrate(type_name, version, current_version, bytes)?
                .map_or(Cow::Borrowed(bytes), Cow::Owned))
        } else {
            Ok(Cow::Borrowed(bytes))
        }
    }

    /// Run breaking migration chain from `from_version` to `to_version`.
    ///
    /// Only applies registered breaking migration steps. Steps without a
    /// registered migration are assumed non-breaking and pass through unchanged.
    ///
    /// Returns `Some(migrated_bytes)` if any breaking migration was applied,
    /// `None` if no breaking migrations exist in the range.
    ///
    /// # Errors
    ///
    /// Returns an error if a registered migration function fails.
    pub fn migrate(
        &self,
        type_name: &str,
        from_version: u32,
        to_version: u32,
        data: &[u8],
    ) -> Result<Option<Vec<u8>>> {
        if from_version >= to_version {
            return Ok(None);
        }

        let mut current = None::<Vec<u8>>;
        let mut version = from_version;

        while version < to_version {
            let next_version = version + 1;
            let key = (type_name, version, next_version);

            if let Some(migration_fn) = self.migrations.get(&key) {
                let input = current.as_deref().unwrap_or(data);
                current = Some(migration_fn(input)?);
            }

            version = next_version;
        }

        Ok(current)
    }
}

impl Default for MigrationRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// Register breaking migrations.
///
/// Non-breaking changes (adding/removing fields while preserving ordinal
/// ordering and type compatibility) are handled by Cap'n Proto natively.
///
/// NOTE: recapn requires contiguous ordinals in schema definitions (no holes).
/// When removing a field, re-pack ordinals and keep model pack/unpack code
/// aligned in the same change.
const fn register_migrations(_registry: &mut MigrationRegistry) {
    // No breaking migrations yet. Example of a future breaking migration:
    //
    // _registry.register("User", 1, 2, |data| { ... });
}
