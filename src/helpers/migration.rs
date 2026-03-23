//! Schema versioning and automatic migration infrastructure.
//!
//! Provides a central registry for tracking schema versions and running
//! migration chains when loading older data. This prevents evergrowing
//! bloat from deprecated fields across synced devices.

use std::collections::HashMap;
use std::sync::LazyLock;

use anyhow::{bail, Result};

use crate::helpers::sync::upgrade_status::{
    clear_upgrade_status, set_upgrade_status, UpgradeDomain,
};

/// Migration function type: transforms old bytes to new bytes.
pub type MigrationFn = fn(&[u8]) -> Result<Vec<u8>>;

/// Migration key: (`type_name`, `from_version`, `to_version`).
type MigrationKey = (&'static str, u32, u32);

/// Global migration registry initialized at startup.
pub static MIGRATION_REGISTRY: LazyLock<MigrationRegistry> = LazyLock::new(|| {
    let mut registry = MigrationRegistry::new();

    register_migrations(&mut registry);

    registry
});

/// Central registry for schema versions and migrations.
pub struct MigrationRegistry {
    /// Direct migrations: (type, from, to) -> `migration_fn`.
    migrations: HashMap<MigrationKey, MigrationFn>,

    /// Current schema versions by type.
    current_versions: HashMap<&'static str, u32>,
}

impl MigrationRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self {
            migrations: HashMap::new(),
            current_versions: HashMap::new(),
        }
    }

    /// Register a migration from one version to the next.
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

    /// Set the current schema version for a type.
    pub fn set_current_version(&mut self, type_name: &'static str, version: u32) {
        self.current_versions.insert(type_name, version);
    }

    /// Get current version for a type.
    #[must_use]
    pub fn current_version(&self, type_name: &str) -> u32 {
        self.current_versions.get(type_name).copied().unwrap_or(1)
    }

    /// Migrate data to current version.
    ///
    /// Returns `(migrated_data, was_migrated)`.
    /// If the data is already current, returns it as-is with `was_migrated = false`.
    ///
    /// # Errors
    ///
    /// Returns an error if:
    /// - The data has a future version (version > current)
    /// - A required migration is missing
    pub fn migrate_to_current(&self, type_name: &str, data: &[u8]) -> Result<(Vec<u8>, bool)> {
        if data.len() < 4 {
            return self.migrate_from_version(type_name, 1, data);
        }

        let version = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
        let current = self.current_version(type_name);

        if version == current {
            return Ok((data.to_vec(), false));
        }

        if version > current {
            bail!("Future version {version} for {type_name} (current: {current})");
        }

        let payload = &data[4..];
        self.migrate_from_version(type_name, version, payload)
    }

    /// Walk the migration chain from `old_version` to current.
    fn migrate_from_version(
        &self,
        type_name: &str,
        from_version: u32,
        data: &[u8],
    ) -> Result<(Vec<u8>, bool)> {
        let current = self.current_version(type_name);
        let mut data = data.to_vec();
        let mut version = from_version;

        set_upgrade_status(UpgradeDomain::Schema, 1);

        while version < current {
            let next_version = version + 1;
            let key = (type_name, version, next_version);

            let migration_fn = self.migrations.get(&key).ok_or_else(|| {
                anyhow::anyhow!("No migration from {version} to {next_version} for {type_name}")
            })?;

            data = migration_fn(&data)?;
            version = next_version;
        }

        let mut result = current.to_le_bytes().to_vec();
        result.extend(data);

        clear_upgrade_status();

        Ok((result, true))
    }
}

impl Default for MigrationRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// Trait for types that support versioned serialization.
#[allow(dead_code)]
pub trait Migratable: Sized {
    /// Type name for registry lookup.
    const TYPE_NAME: &'static str;

    /// Current schema version.
    const CURRENT_VERSION: u32;

    /// Serialize with version header.
    fn serialize(&self) -> Result<Vec<u8>> {
        let mut result = Self::CURRENT_VERSION.to_le_bytes().to_vec();
        result.extend(self.serialize_payload()?);
        Ok(result)
    }

    /// Serialize payload (version-specific).
    fn serialize_payload(&self) -> Result<Vec<u8>>;

    /// Deserialize with automatic migration.
    fn deserialize(data: &[u8]) -> Result<Self> {
        let (migrated, _) = MIGRATION_REGISTRY.migrate_to_current(Self::TYPE_NAME, data)?;
        let payload = &migrated[4..];
        Self::deserialize_payload(payload)
    }

    /// Deserialize payload (current version only).
    fn deserialize_payload(data: &[u8]) -> Result<Self>;
}

/// Register all type migrations.
fn register_migrations(registry: &mut MigrationRegistry) {
    registry.set_current_version("User", 1);
    registry.set_current_version("TotpTokenList", 1);
    registry.set_current_version("AppState", 1);
    registry.set_current_version("ContactList", 1);
    registry.set_current_version("ConversationIndex", 1);
    registry.set_current_version("ChatMessageList", 2);
    registry.set_current_version("PendingOperation", 1);

    // ChatMessageList v1→v2: added readAt field.
    // Cap'n Proto handles missing fields natively (default 0), so passthrough.
    registry.register("ChatMessageList", 1, 2, |data| Ok(data.to_vec()));
}
