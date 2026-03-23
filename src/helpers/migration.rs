//! Schema versioning and automatic migration infrastructure.
//!
//! Cap'n Proto handles non-breaking changes (add/remove fields) natively via
//! default values and ignored unknown ordinals. The migration registry exists
//! for breaking changes (type changes, ordinal reuse) where data transformation
//! is required.
//!
//! Each schema embeds a `schemaVersion` field (default 1). On read, the version
//! is checked; if stale, `load_local` triggers background cleanup. Breaking
//! migrations are registered here and applied during deserialization.

use std::collections::HashMap;
use std::sync::LazyLock;

use anyhow::Result;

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

    /// Register a breaking migration from one version to the next.
    pub fn register(
        &mut self,
        type_name: &'static str,
        from_version: u32,
        to_version: u32,
        migration_fn: MigrationFn,
    ) {
        self.migrations
            .insert((type_name, from_version, to_version), migration_fn);
    }

    /// Check if a breaking migration exists for the given type and version.
    #[must_use]
    pub fn has_migration(&self, type_name: &str, from_version: u32, to_version: u32) -> bool {
        self.migrations
            .contains_key(&(type_name, from_version, to_version))
    }

    /// Run breaking migration chain from `from_version` to `to_version`.
    ///
    /// Returns migrated bytes. Returns `None` if no migrations needed.
    ///
    /// # Errors
    ///
    /// Returns an error if a required migration step is missing.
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

        let mut data = data.to_vec();
        let mut version = from_version;

        while version < to_version {
            let next_version = version + 1;
            let key = (type_name, version, next_version);

            let migration_fn = self.migrations.get(&key).ok_or_else(|| {
                anyhow::anyhow!("No migration from v{version} to v{next_version} for {type_name}")
            })?;

            data = migration_fn(&data)?;
            version = next_version;
        }

        Ok(Some(data))
    }
}

impl Default for MigrationRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// Register breaking migrations.
///
/// Non-breaking changes (add/remove fields with defaults) are handled by
/// Cap'n Proto natively — no registration needed.
const fn register_migrations(_registry: &mut MigrationRegistry) {
    // No breaking migrations yet. Example of a future breaking migration:
    //
    // registry.register("ChatMessageList", 2, 3, |data| {
    //     let old = unpack::<v2_schema::ChatMessageList, _>(data, |root| { ... })?;
    //     pack_versioned::<v3_schema::ChatMessageList>(3, |mut root| {
    //         // transform old → new (dropping deprecated fields, changing types)
    //     })
    // });
}
