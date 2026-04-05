# Abstraction & Simplification Plan

## Executive Summary

The codebase has three well-designed abstractions — `CrdtModel`, `DhtSubkey`, and the sync handler registry — but several domains bypass them with hand-rolled equivalents. This plan consolidates those deviations.

---

## 1. `AppState` bypasses the `CrdtModel` trait

**Where:** `src/models/app_state.rs`

**Problem:** `AppState` manually implements its own dual-format persistence (Cap'n Proto col 0 + automerge col 1), custom `persist()`, `hydrate()`, `enqueue_persist()`, and a dedicated `mpsc` background queue — all of which duplicate what `CrdtModel` + `save_and_enqueue()` + the sync drain loop already provide.

**Evidence:**
- Hand-rolled `table_store::load_opt` / `table_store::store` calls (lines 100, 181, 195, 203)
- Custom `OnceLock<mpsc::UnboundedSender>` persist queue (`PERSIST_TX`) duplicating `sync::queue`
- Manual `reconcile_to_automerge` / `from_automerge` calls (lines 195–202)
- Special-cased `sync_app_state()` in `IdentityContext` that manually loads from `oo_app_state` table

**Fix:** Implement `CrdtModel for AppState`. Replace `persist()` with `save_and_enqueue()`. Delete `PERSIST_TX`, `init_persist_queue()`, `PersistRequest`, and the custom `enqueue_persist()`. The sync handler already exists (`OpType::AppState`), so this is pure deletion.

**Complexity:** Medium — `AppState::hydrate()` has reconciliation logic with canonical nav items that needs to stay, but can become a post-load step.

---

## 2. `LocalConversation` duplicates the dual-format storage pattern

**Where:** `src/chat/local_store.rs`

**Problem:** `LocalConversation` re-implements the exact same dual-column (Cap'n Proto + automerge) load/save pattern that `store_trait.rs` provides via `save_local` / `load_local`. It also duplicates the `spawn_blocking` offload pattern for serialization.

**Evidence:**
- Own `COL_SNAPSHOT` / `COL_AUTOMERGE` / `CONV_TABLE_COLS` constants (lines 36–39)
- Own `pack_local_conversation` / `unpack_local_conversation` functions
- Own `load()` / `save()` with identical fallback logic (try snapshot → try automerge → default)
- Duplicate `save` and `save_for_account` with near-identical code
- Direct `Table::open` calls instead of using `table_store::load_opt` / `table_store::store`

**Fix:** Make `LocalConversation` implement `CrdtModel` (it already has `Reconcile + Hydrate`). Replace `load()`/`save()` with `load_local::<LocalConversation>` / `save_local::<LocalConversation>`. The composite key (`account_id\0manifest_key`) can be the storage key. Delete ~100 lines of duplicate plumbing.

**Complexity:** Medium — the composite key pattern and `save_for_account` variant need a small adapter, and `LocalConversation` doesn't sync to DHT (local-only), so `OP_TYPE`/`feature_id` would be no-ops.

---

## 3. `user/store.rs` — raw `table_store` calls without abstraction

**Where:** `src/models/user/store.rs`

**Problem:** 20+ direct `table_store::load_opt` / `table_store::store` / `table_store::delete` calls with hand-threaded table names, column counts, and column indices. Every function repeats the same `(TABLE, COLS, COL, key)` tuple.

**Evidence:** Every function in the file passes the same constants manually.

**Fix:** Introduce a lightweight `TypedTable` wrapper (or reuse the existing `Table` struct from `table_store.rs`) that binds `(table_name, cols)` once:

```rust
let users = TypedTable::new("oo_users", 2);
users.load_opt(COL_USER, key).await
users.store(COL_USER, key, bytes).await
```

The `Table` struct in `table_store.rs` already exists and does exactly this (`Table::open`, `table.load_opt`, `table.store`). `local_store.rs` uses it but `user/store.rs` doesn't.

**Complexity:** Low — mechanical refactor, no logic changes.

---

## 4. Inconsistent persist-and-sync pattern

**Where:** `ContactList`, `TotpTokenList`, `ConversationIndex`, `AppState`

**Problem:** Three models (`ContactList`, `TotpTokenList`, `ConversationIndex`) correctly delegate to `save_and_enqueue::<Self>()` via identical `persist_and_sync()` methods. `AppState` uses a completely different path. This creates two mental models for the same operation.

**Evidence:**
- `ContactList::persist_and_sync` → `save_and_enqueue::<Self>` ✓
- `TotpTokenList::persist_and_sync` → `save_and_enqueue::<Self>` ✓
- `ConversationIndex::save_and_enqueue` → `save_and_enqueue::<Self>` ✓
- `AppState::persist` → manual `table_store::store` × 2 + manual automerge ✗

**Fix:** Unified once `AppState` implements `CrdtModel` (see #1). Also standardize the method name: `persist_and_sync` vs `save_and_enqueue` — pick one.

**Complexity:** Low — naming alignment after #1 lands.

---

## 5. `IdentityContext::sync_app_state()` — special case that should be generic

**Where:** `src/identity/context.rs` lines 135–148

**Problem:** `sync_app_state()` is a one-off method that manually loads from a specific table, deserializes, and calls `write_to()`. Meanwhile `sync_subkey<T>()` handles `SyncProfile` and `SyncSecurity` generically. `AppState` should follow the same `DhtSubkey` or `CrdtModel` path.

**Fix:** Once `AppState` implements `CrdtModel` (see #1), replace `sync_app_state()` with `sync_child_crdt::<AppState>()` or fold it into the `DhtSubkey` pattern. Delete the special-case method.

**Complexity:** Low — follows from #1.

---

## 6. Conv sync handlers are repetitive — could use `ConvSubkey` generically

**Where:** `src/chat/record.rs` — `sync_conv_feed`, `sync_conv_manifest`, `sync_conv_roster`, `sync_conv_key_ring`

**Problem:** Four nearly identical async functions that each:
1. Extract `target_key` from `op.payload`
2. Open a `ConvSyncCtx`
3. Load local data
4. Call `reconcile_write` to DHT

The `ConvSubkey` trait was designed to abstract this, but the trait's constants (`ENCRYPTED`, `OP_TYPE`) were deleted as dead code because nothing reads them via the trait. The functions remain as manual dispatches.

**Fix:** Restore `ConvSubkey::SUBKEY` (which still exists) and add a generic `sync_conv_subkey::<T: ConvSubkey>()` function that replaces the four identical functions. Register one handler parameterized by type instead of four separate handler entries.

**Complexity:** Medium — the feed subkey is member-index-dependent (not fixed), so it needs special handling.

---

## 7. `delete_all_user_data` hardcodes table names

**Where:** `src/models/user/store.rs` lines 122–151

**Problem:** The account deletion cascade hardcodes table names (`"oo_app_state"`, `"oo_totp"`, `"oo_chat_contacts"`, etc.) instead of deriving them from `CrdtModel::ID`. Adding a new `CrdtModel` requires remembering to update this list.

**Fix:** Maintain a registry of all `CrdtModel` table names (or iterate `CrdtModel` impls at compile time via a const array). Delete cascade becomes:

```rust
for table in CRDT_MODEL_TABLES {
    let _ = table_store::delete(table, TABLE_COLS, COL_SNAPSHOT, akey).await;
    let _ = table_store::delete(table, TABLE_COLS, COL_AUTOMERGE, akey).await;
}
```

**Complexity:** Low — add a `const TABLES` list or use the handler registry.

---

## 8. `unpack` return types inconsistent — some return `(T, u32)`, some return `T`

**Where:** `CrdtModel::unpack` vs `unpack_totp_list` / `unpack_conversation_index`

**Problem:** The raw unpack functions return `(Data, schema_version)` tuples, but `CrdtModel::unpack` discards the version via `.map(|(data, _)| data)`. This means migration-aware unpacking can't use the trait.

**Fix:** Either:
- (a) Add `const SCHEMA_VERSION: u32` to `CrdtModel` and handle migration inside the trait's `unpack`, or
- (b) Have `CrdtModel::unpack` return `(Self, u32)` and let `load_local` use the version for stale-rewrite checks.

Option (a) is cleaner — the trait already handles dual-format load/save, adding migration awareness completes it.

**Complexity:** Medium — requires touching all `CrdtModel` impls.

---

## Priority Order

| Priority | Item | Impact | Effort |
|----------|------|--------|--------|
| 1 | #3 — `user/store.rs` → use `Table` | Low risk, immediate cleanup | Low |
| 2 | #4 — Standardize `persist_and_sync` naming | Consistency | Low |
| 3 | #1 — `AppState` → `CrdtModel` | Deletes ~80 lines of duplication | Medium |
| 4 | #5 — Delete `sync_app_state()` special case | Follows from #1 | Low |
| 5 | #2 — `LocalConversation` → `CrdtModel` | Deletes ~100 lines | Medium |
| 6 | #7 — Registry-driven delete cascade | Prevents future bugs | Low |
| 7 | #6 — Generic conv subkey sync | Reduces 4 functions to 1 | Medium |
| 8 | #8 — Migration-aware `CrdtModel::unpack` | Future-proofing | Medium |
