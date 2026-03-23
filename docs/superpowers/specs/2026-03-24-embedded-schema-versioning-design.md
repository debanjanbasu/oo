# Embedded Schema Versioning Design

> Replaces the manual 4-byte LE u32 prefix pattern with Cap'n Proto-native embedded `schemaVersion` fields and background cleanup.

## Problem

All 8 Cap'n Proto-serialized models manually prepend `Xu32.to_le_bytes().to_vec()` on write and strip `&migrated[4..]` on read. This pattern is:

- Duplicated across every model's `pack`/`unpack` functions
- Error-prone (easy to forget the prefix or strip wrong bytes)
- Adds 4 bytes per record for no reason
- Doesn't leverage Cap'n Proto's native schema evolution

## Solution

Embed `schemaVersion` directly in each Cap'n Proto struct. Cap'n Proto's default value mechanism handles backward compatibility for old data (missing field reads as default `1`). Deprecated field bytes are ignored on read and dropped on the next write via background cleanup.

## Architecture

### Schema Evolution

Cap'n Proto (via recapn) handles non-breaking changes natively:

- **Add field with default**: Old data missing field → reader sees default value
- **Remove field**: Old data with extra bytes → reader ignores them at the ordinal level
- **Type change**: Requires explicit migration (transform old format to new)

This means the `schemaVersion` field is purely informational for the first two cases — Cap'n Proto handles them. The version only gates behavior for breaking changes.

### Data Flow

```
Write (pack):
    model → pack_capnp() → set schemaVersion = CURRENT → packed bytes → TableDB

Read (unpack):
    TableDB bytes → unpack_capnp() → read schemaVersion → return (model, version)

Load with cleanup:
    load_local()
      → unpack_capnp() → (model, version)
      → if version < CURRENT:
          return model immediately (fast)
          spawn(async { model.pack_capnp() → TableDB store })  // background cleanup
      → else:
          return model
```

### Schema Format

Each struct gets `schemaVersion` as its **last** field:

```capnp
struct ChatMessageList {
    messages @0 :List(ChatMessage);
    lastUpdated @1 :UInt64;
    schemaVersion @2 :UInt32 = 1;  # default 1 for old data without this field
}
```

### When to Bump Version

| Change | Version Bump | Migration Function | Cleanup |
|--------|-------------|-------------------|---------|
| Add field with default | No | None | N/A |
| Remove field | Optional (track only) | None | Background on next read |
| Type change | Yes | Register in `MIGRATION_REGISTRY` | On read via migration fn |
| Rename (reuse ordinal) | Yes | Register in `MIGRATION_REGISTRY` | On read via migration fn |

### Background Cleanup

Two modes:

1. **Individual read cleanup** (common): `load_local` detects stale version, returns data immediately, spawns `async move { table_store::store(...) }`. Silent, no UI feedback. Milliseconds.

2. **Bulk scan** (app startup): Follows `recompression_manager` pattern — scan all tables, identify stale data, batch-clean. Uses `UPGRADE_STATUS` signal with `UpgradeDomain::Schema` for ActivityLine progress bar + NetworkStatusBar spinner.

### UI Integration

| Operation | ActivityLine | NetworkStatusBar | SyncStatusModal |
|-----------|-------------|-----------------|-----------------|
| Individual read cleanup | None | None | None |
| Bulk schema scan | Progress bar (determinate) | Spinner (yellow) | Pending queue |

Uses existing `UPGRADE_STATUS` GlobalSignal — no new UI components needed.

## Implementation

### Changes by File

| File | Change |
|------|--------|
| `src/schemas/user.capnp` | Add `schemaVersion @7 :UInt32 = 1` |
| `src/schemas/totp.capnp` | Add `schemaVersion @1 :UInt32 = 1` to `TotpTokenList` |
| `src/schemas/app_state.capnp` | Add `schemaVersion @2 :UInt32 = 1` to `AppState` |
| `src/schemas/chat.capnp` | Add `schemaVersion` to `ChatMessageList`, `ChatContactList`, `ConversationIndex` |
| `src/schemas/pending_operation.capnp` | Add `schemaVersion @9 :UInt32 = 1` |
| `src/helpers/capnp.rs` | No changes needed (pack/unpack are already generic) |
| `src/helpers/migration.rs` | Simplify: remove manual prefix parsing, remove no-op migration |
| `src/helpers/sync/store_trait.rs` | Add `CURRENT_SCHEMA_VERSION`, change `unpack_capnp` return type, update `load_local` with cleanup |
| `src/models/user/mod.rs` | Remove `to_le_bytes()` prefix, return version from unpack |
| `src/models/totp.rs` | Remove prefix, return version from unpack |
| `src/models/app_state.rs` | Remove prefix, return version from unpack |
| `src/models/chat/contact.rs` | Remove prefix, return version from unpack |
| `src/models/chat/conversation.rs` | Remove prefix, return version from unpack |
| `src/models/chat/message.rs` | Remove prefix, return version from unpack |
| `src/models/pending_operation.rs` | Remove prefix, return version from unpack |

### Trait Changes

```rust
pub trait DhtSyncable: Sized + Default + Reconcile + Hydrate {
    // Existing constants...
    const CURRENT_SCHEMA_VERSION: u32;  // NEW

    fn pack_capnp(&self) -> Result<Vec<u8>>;
    fn unpack_capnp(bytes: &[u8]) -> Result<(Self, u32)>;  // CHANGED: returns (data, version)

    async fn load_local(key: &[u8]) -> Result<Self> {
        let Some(bytes) = table_store::load_opt(...).await? else {
            return Ok(Self::default());
        };
        let (data, version) = Self::unpack_capnp(&bytes)?;
        if version < Self::CURRENT_SCHEMA_VERSION {
            let cleaned = data.pack_capnp()?;
            spawn(async move {
                table_store::store(..., &cleaned).await.ok();
            });
        }
        Ok(data)
    }
}
```

### Macro Changes

```rust
macro_rules! impl_dht_syncable {
    ($type:ty {
        table: $table:expr, cols: $cols:expr, col: $col:expr,
        subkey: $subkey:expr, domain: $domain:expr, op_type: $op_type:expr,
        schema_version: $version:expr,  // NEW
        pack: $pack:expr, unpack: $unpack:expr $(,)?
    }) => { ... };
}
```

### Non-DhtSyncable Models

`User` and `AppState` don't use `DhtSyncable` trait. They get the same pattern but implement it directly:

- `to_packed_capnp()` sets `schema_version` field
- `from_packed_capnp()` returns version alongside data
- `load_user()` / `hydrate()` checks version and spawns cleanup if needed

## Verification

1. `cargo check` — no errors
2. `cargo clippy` — no new warnings
3. Manual test: create user, verify TableDB bytes have embedded version
4. Manual test: change a schema version, verify background cleanup fires on next read
