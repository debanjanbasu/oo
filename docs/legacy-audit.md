# Legacy Pattern Audit — Greenfield Cleanup Opportunities

This project has no deployed users and no backward-compatibility obligations.
Every item below is safe to remove or simplify immediately.

---

## Category 1 — Dead Migration Infrastructure (remove entirely)

### L1. Migration registry is empty — delete the entire system

**File:** `src/helpers/migration.rs` (236 lines)

The `MigrationRegistry` has **zero registered migrations** (`register_migrations`
is a `const fn` with an empty body, L226). The entire file — registry, rewrite
queue, `migrate_and_unpack`, `enqueue_stale_rewrite`, background rewrite task —
exists to handle breaking schema changes that have never occurred.

**What to delete:**
- `src/helpers/migration.rs` (entire file)
- `Packable` trait in `src/models/user/mod.rs` L227–251 (single implementer,
  only used to route through the migration system)
- `migrate_and_unpack` call in `load_user()` (L270–275) — replace with direct
  `User::from_packed_capnp(bytes)`
- Stale-rewrite background spawn in `load_user()` (L278–288) — no stale data
  exists in greenfield
- `USER_TYPE_NAME` const (L24)

**Impact:** Removes 236 lines + ~30 lines in `user/mod.rs`. Eliminates a
background `mpsc` task, a `LazyLock`, and an `OnceLock` that run for no purpose.

---

### L2. `load_local<T>` stale-version background repack — remove

**File:** `src/helpers/sync/store_trait.rs` L87–95

```rust
if version < T::SCHEMA_VERSION {
    let repacked = value.pack()?;
    let key = key.to_vec();
    crate::helpers::spawn(async move {
        let _ = table_store::store(...).await;
    });
}
```

All `CrdtModel` types are at `SCHEMA_VERSION = 1`. There is no old data.
This code spawns a fire-and-forget background task that can never be triggered.

**Action:** Remove the version check and background repack block.

---

### L3. `CrdtModel::SCHEMA_VERSION` and schema version in all pack/unpack — simplify

**Files:** `store_trait.rs`, `totp.rs`, `contact.rs`, `conversation.rs`,
`app_state.rs`, `local_store.rs`

Every `pack` call writes `root.schema_version().set(VERSION)` and every `unpack`
reads it back. In greenfield with no migrations, this is ceremonial overhead.

**Action:** Keep the schema version **field** in `.capnp` schemas (zero cost, future-proofs
the wire format), but remove:
- `const SCHEMA_VERSION` from `CrdtModel` trait (and all impls)
- Version comparison logic in `load_local`, `local_store::load_for_account`
- Background repack tasks triggered by version mismatch

The `schemaVersion` field in Cap'n Proto defaults to 1 automatically and costs
nothing to keep in the schema definition.

---

## Category 2 — Legacy Compression Compat (simplify heavily)

### L4. Multi-version dictionary registry — overkill for greenfield

**File:** `src/compression/codec.rs` L96–125

`DictionaryRegistry` maintains up to 8 dictionary versions simultaneously with
an eviction policy. In greenfield, there is only ever version 1 (the embedded
dict) until training produces version 2. The multi-version registry, version
lookup table, and `MAX_DICT_VERSIONS` eviction are premature.

**Action:** Simplify to track only `current` + `previous` (2 versions max).
The `HashMap<u64, Arc<[u8]>>` can become `[Option<Arc<[u8]>>; 2]` or just
two named fields. This also simplifies `decompress_with_version_blocking`.

---

### L5. Three-level decompression fallback chain — remove legacy fallbacks

**File:** `src/compression/codec.rs` L267–298

`decompress_with_version_blocking` tries:
1. Requested version dictionary
2. Current version dictionary (with warning)
3. Plain decompression (with "pre-versioning" warning)

Steps 2 and 3 exist to handle data that predates the versioning system.
In greenfield, all data has been written with proper version headers from day one.

**Action:** Remove fallback steps 2 and 3. If the requested version dictionary
isn't found, return an error immediately. This eliminates silent data corruption
where plain decompression succeeds on garbage.

---

### L6. `recompression.rs` — entire module is premature

**File:** `src/compression/recompression.rs` (204 lines)

The recompression system (background task, version tracking via `OLD_VERSION_COUNT`,
table-scanning migration, old dictionary cleanup) exists to migrate data from old
dictionary versions to new ones. Since the app is greenfield:
- Dictionary training has never produced a v2 dictionary
- No old-version data exists to recompress
- The `UPGRADE_STATUS` signal and Activity UI for recompression progress serve
  no current purpose

**Action:** Delete `recompression.rs` entirely. When dictionary training actually
ships a v2, recompression can be re-introduced with a simpler design. Also remove:
- `recompression::track_version` calls in `table_store.rs` L57 and `store.rs` L191–195
- `recompression::notify_recompress()` in `codec.rs::swap_dict`
- `spawn_recompressor()` call in startup
- `UPGRADE_STATUS` signal (if no other consumer exists)

---

### L7. `decompress` header-too-short fallback — remove

**File:** `src/compression/codec.rs` L239–250

```rust
if data.len() < VERSION_HEADER_BYTES {
    // fallback to plain or v1 decompression
}
```

All data written by this app has an 8-byte version header. Data shorter than
8 bytes is either empty or corrupt, not "pre-versioning legacy data."

**Action:** Replace with `bail!("compressed data too short")`.

---

## Category 3 — Legacy Link/Contact Format Handling

### L8. `parse_legacy_chat_link` — remove

**File:** `src/chat/chat_helpers.rs` L43–57, L114–118

Parses old-style `oo://chat?user=X&dht=Y` links. The current format uses
`oo://chat?data=BASE64`. No user has ever received a legacy-format link.

**Action:** Delete `parse_legacy_chat_link` function and the call site at L114–118.

---

### L9. Legacy third-field tolerance in contact parsing — remove

**File:** `src/chat/chat_helpers.rs` L142–146

```rust
// Backward compatibility: accept an optional third field (legacy temporary expiry)
if parts.next().is_some() && parts.next().is_some() {
    return Err(ChatInputError::InvalidFormat);
}
```

This accepts a pipe-delimited payload with 2 or 3 fields (old format had an
expiry field). In greenfield, the format is exactly `username|dht_key` — reject
anything with more than 2 fields unconditionally.

**Action:** Simplify to `if parts.next().is_some() { return Err(InvalidFormat); }`.

---

### L10. `TotpAlgorithm` "legacy Cap'n Proto" comments — remove comments

**File:** `src/models/totp.rs` L24, L33

Comments reference "preserving backward compatibility with existing data" and
"matching legacy Cap'n Proto `Text` field values." The string values (`SHA1`,
`SHA256`, `SHA512`) are simply the canonical names — they're not legacy-specific.

**Action:** Remove misleading "legacy" and "backward compatibility" comments.
The `as_str()` and `from_str_lossy()` methods are fine as-is.

---

## Category 4 — Legacy Table Cleanup in Delete Cascade

### L11. Legacy table deletion in `delete_all_user_data` — remove

**File:** `src/models/user/store.rs` L160–163

```rust
// Legacy table names (pre-CrdtModel migration)
for table in ["oo_chat_contacts", "oo_chat_conv_idx"] {
    let _ = table_store::delete(table, 1, 0, akey).await;
}
```

These tables never existed in this greenfield project. They were from a
pre-`CrdtModel` design that was never shipped.

**Action:** Delete these 4 lines.

---

## Category 5 — Reserved DHT Subkeys

### L12. Subkey 7 "historical dictionary slot" reservation — reclaim

**File:** `docs/dht-architecture.md` L44, L64

Subkey 7 is documented as "Reserved (historical dictionary slot; currently unused)"
with a note about "preserving compatibility with older layouts." No older layout
has ever been deployed.

**Action:** Remove the reservation and mark subkey 7 as available for the next
feature. Update docs accordingly.

---

## Category 6 — Automerge Fallback in Dual-Format Storage

### L13. `load_local<T>` automerge fallback path — remove

**File:** `src/helpers/sync/store_trait.rs` L99–102

```rust
// Fallback: automerge doc (migration from pre-dual-format data)
if let Some(bytes) = table_store::load_opt(&name, TABLE_COLS, COL_AUTOMERGE, key).await? {
    return from_automerge(&bytes);
}
```

This handles data written before dual-format (Cap'n Proto + automerge) storage
was introduced. In greenfield, all writes go through `save_local` which always
writes the Cap'n Proto snapshot. The automerge-only fallback is dead code.

**Action:** Remove the automerge fallback. If the snapshot doesn't exist, return
`T::default()` directly.

---

### L14. `ensure_automerge_current` snapshot-missing fallback — simplify

**File:** `src/helpers/sync/store_trait.rs` L148–154

```rust
let Some(snapshot_bytes) = snapshot_bytes else {
    return table_store::load_opt(name, TABLE_COLS, COL_AUTOMERGE, key).await;
};
```

Same pattern: falls back to raw automerge doc when no snapshot exists.
In greenfield, a missing snapshot means the model was never saved, not that
it's in a pre-dual-format state.

**Action:** Replace with `return Ok(None)` when snapshot is missing.

---

## Category 7 — Platform Stubs That Will Never Execute

### L15. `qr_scanner.rs` Linux desktop fallback — stub or remove

**File:** `src/helpers/platform/qr_scanner.rs` L162–175

The Linux fallback module's functions all return `false` or empty strings.
Linux desktop is not a target platform (project targets mobile + web).

**Action:** If Linux desktop is truly not a target, remove the fallback module
and let compilation fail early if someone tries to build for Linux without
implementing platform support. Otherwise, mark as intentional no-op.

---

## Category 8 — RwLock Platform Split

### L16. Duplicated `read_registry`/`write_registry` for WASM vs native

**File:** `src/compression/codec.rs` L66–94

Four nearly identical functions exist — two for `parking_lot::RwLock` (native)
and two for `std::sync::RwLock` (WASM). This is because `parking_lot` doesn't
compile on WASM.

**Action:** Use a type alias to abstract the lock type:
```rust
#[cfg(not(target_arch = "wasm32"))]
type Lock<T> = parking_lot::RwLock<T>;
#[cfg(target_arch = "wasm32")]
type Lock<T> = std::sync::RwLock<T>;
```
Then unify the `read_registry`/`write_registry` functions. The WASM version
needs poison recovery, so a small wrapper trait or function handles that.

---

## Summary Table

| # | Category | Lines Saved | Effort | Risk |
|---|----------|-------------|--------|------|
| L1 | Migration registry | ~266 | Medium | None — zero migrations registered |
| L2 | Stale repack in load_local | ~10 | Quick | None |
| L3 | Schema version ceremony | ~20 | Quick | None (keep .capnp field) |
| L4 | Multi-version dict registry | ~30 | Medium | Low |
| L5 | Decompression fallback chain | ~20 | Quick | None |
| L6 | Recompression module | ~204 | Medium | None — no old data exists |
| L7 | Header-too-short fallback | ~10 | Quick | None |
| L8 | Legacy chat link parser | ~20 | Quick | None |
| L9 | Third-field tolerance | ~5 | Quick | None |
| L10 | Misleading legacy comments | ~4 | Quick | None |
| L11 | Legacy table delete | ~4 | Quick | None |
| L12 | DHT subkey 7 reservation | Doc only | Quick | None |
| L13 | Automerge fallback in load | ~5 | Quick | None |
| L14 | Snapshot-missing fallback | ~3 | Quick | None |
| L15 | Linux desktop stub | ~15 | Quick | Low |
| L16 | RwLock platform split | ~15 | Medium | Low |

**Total removable lines:** ~630+  
**Net complexity reduction:** Eliminates 1 background task (migration rewrite),
1 background task (recompression), 2 global statics, 1 trait (`Packable`),
multi-version dictionary management, and 3 fallback/compat code paths.

---

## Suggested Execution Order

### Phase 1 — Safe quick deletes (zero risk)
1. L8: Delete `parse_legacy_chat_link`
2. L9: Simplify third-field tolerance
3. L10: Remove legacy comments in `totp.rs`
4. L11: Remove legacy table delete in `store.rs`
5. L13: Remove automerge fallback in `load_local`
6. L14: Simplify snapshot-missing fallback
7. L2: Remove stale-version repack in `load_local`

### Phase 2 — Larger removals
8. L1: Delete migration registry + `Packable` trait + stale rewrite queue
9. L6: Delete `recompression.rs` + all tracking call sites + `UPGRADE_STATUS`
10. L5 + L7: Simplify decompression to fail instead of fallback

### Phase 3 — Structural simplifications
11. L4: Simplify dictionary registry to current + previous
12. L16: Unify RwLock platform split
13. L3: Remove `SCHEMA_VERSION` from `CrdtModel` trait
14. L12: Reclaim DHT subkey 7
15. L15: Remove Linux desktop stubs (if platform confirmed not targeted)
