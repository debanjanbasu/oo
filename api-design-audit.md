# API Design Audit Report

## 1. Inconsistent Function Signatures

### 1.1 `table_store` — `column_count` parameter repeated on every call

**File:** `src/veilid/table_store.rs` — lines 26-56

**Current:**
```rust
pub async fn delete(table_name: &str, column_count: u32, column: u32, key: &[u8]) -> Result<()>
pub async fn store(table_name: &str, column_count: u32, column: u32, key: &[u8], value: &[u8]) -> Result<()>
pub async fn load_opt(table_name: &str, column_count: u32, column: u32, key: &[u8]) -> Result<Option<Vec<u8>>>
```

Every caller must pass `column_count` even though it's a static constant defined at every callsite (e.g., `USER_TABLE_COLS`, `PENDING_OPS_COLS`). This is error-prone — passing the wrong column count silently corrupts data.

**Better API:**
```rust
// Option A: Table handle pattern
pub struct Table { db: Arc<TableDB>, cols: u32 }
impl Table {
    pub async fn delete(&self, column: u32, key: &[u8]) -> Result<()>
    pub async fn store(&self, column: u32, key: &[u8], value: &[u8]) -> Result<()>
    pub async fn load_opt(&self, column: u32, key: &[u8]) -> Result<Option<Vec<u8>>>
}
pub async fn open_table(table_name: &str, column_count: u32) -> Result<Table>
```

Callers would do `let table = open_table("oo_users", 2).await?; table.load_opt(COL_USER, key).await?` — column_count captured once at open time.

---

### 1.2 `dht_store::store` vs `dht_store::load_opt` — asymmetric `domain` parameter

**File:** `src/veilid/dht_store.rs` — lines 158-180

**Current:**
```rust
pub async fn store(key: &RecordKey, subkey: u32, data: &[u8], secret: &SharedSecret, domain: CompressionDomain) -> Result<()>
pub async fn load_opt(key: &RecordKey, subkey: u32, secret: &SharedSecret, force_refresh: bool, domain: CompressionDomain) -> Result<Option<Vec<u8>>>
```

The `domain` parameter is required on every call, but it's always derivable from the subkey + record type. Callers constantly pass `CompressionDomain::Structured` or `CompressionDomain::Chat` — the same value every time for a given subkey.

**Better API:**
```rust
// Add a trait that maps subkey -> domain, like DhtSubkey already does for SUBKEY + DOMAIN
pub async fn store<S: SubkeySpec>(key: &RecordKey, data: &[u8], secret: &SharedSecret) -> Result<()>
// where SubkeySpec provides both SUBKEY and DOMAIN as associated constants
```

Or at minimum, provide convenience wrappers:
```rust
pub async fn store_structured(key: &RecordKey, subkey: u32, data: &[u8], secret: &SharedSecret) -> Result<()>
pub async fn store_chat(key: &RecordKey, subkey: u32, data: &[u8], secret: &SharedSecret) -> Result<()>
```

---

### 1.3 `dht_store` — `store_unencrypted` hardcodes domain, but `store` requires it

**File:** `src/veilid/dht_store.rs` — lines 182-189

**Current:**
```rust
pub async fn store_unencrypted(key: &RecordKey, subkey: u32, data: &[u8]) -> Result<()> {
    let compressed = compression::compress(data.to_vec(), Some(CompressionDomain::Structured)).await?;
    // ...
}
```

`store_unencrypted` hardcodes `CompressionDomain::Structured` internally, but `store` forces the caller to pass it. Inconsistent — either both should require it or both should infer it.

**Better API:** Be consistent. If `store_unencrypted` can hardcode the domain, so should `store` (via a trait or wrapper). Or neither should hardcode it.

---

## 2. Overly Wide Interfaces

### 2.1 `dht_sync::reencrypt_subkeys` — 4 parameters, 3 are secrets/user

**File:** `src/veilid/dht_sync.rs` — lines 428-467

**Current:**
```rust
pub async fn reencrypt_subkeys(
    dht_key: &RecordKey,
    old_secret: &SharedSecret,
    new_secret: &SharedSecret,
    user: &User,
) -> Result<()>
```

The caller already has a `DhtContext` with `key`, `user`, and `secret`. Only `old_secret` is additional.

**Better API:**
```rust
pub async fn reencrypt_subkeys(ctx: &DhtContext, old_secret: &SharedSecret) -> Result<()>
```

---

### 2.2 `dht_sync::update_conversation_meta` — 4 parameters where 3 are always the same set

**File:** `src/veilid/dht_sync.rs` — lines 535-553

**Current:**
```rust
async fn update_conversation_meta(
    key: RecordKey,
    keypair: Option<KeyPair>,
    secret: &SharedSecret,
    transform: impl FnOnce(&mut ConversationMeta),
) -> Result<()>
```

And then `set_typing_indicator`, `clear_typing_indicator`, `mark_messages_read` each repeat the same `(conversation_key, keypair, secret)` triple.

**Better API:**
```rust
struct ConversationHandle {
    key: RecordKey,
    keypair: Option<KeyPair>,
    secret: SharedSecret,
}
impl ConversationHandle {
    async fn update_meta(&self, transform: impl FnOnce(&mut ConversationMeta)) -> Result<()>
    async fn set_typing(&self) -> Result<()>
    async fn clear_typing(&self) -> Result<()>
    async fn mark_read(&self, timestamp: u64) -> Result<()>
}
```

---

### 2.3 `table_store::store` / `load_opt` / `delete` — 4-5 parameters each

**File:** `src/veilid/table_store.rs` — lines 32-56

**Current:**
```rust
pub async fn store(table_name: &str, column_count: u32, column: u32, key: &[u8], value: &[u8]) -> Result<()>
pub async fn load_opt(table_name: &str, column_count: u32, column: u32, key: &[u8]) -> Result<Option<Vec<u8>>>
pub async fn delete(table_name: &str, column_count: u32, column: u32, key: &[u8]) -> Result<()>
```

Every single caller passes the same `(table_name, column_count, column)` tuple. This is already partially solved by the `DhtSyncable` trait's `TABLE`/`TABLE_COLS`/`COL` constants, but the raw functions still expose the wide interface.

**Better API:** See 1.1 — Table handle pattern.

---

## 3. Leaky Abstractions

### 3.1 Callers must know subkey numbers

**Files:** Multiple
- `src/veilid/dht_sync.rs` — `SUBKEY_PROFILE = 0`, `SUBKEY_SECURITY = 1`, `SUBKEY_APP_STATE = 2`, `SUBKEY_KEYPAIR = 3`, `SUBKEY_POINTERS = 4`
- `src/models/chat/conversation.rs` — `SUBKEY_CONVERSATION_META = 0`
- `src/models/chat/message.rs` — `SUBKEY_LOCAL_MESSAGES = 1`, `SUBKEY_REMOTE_POINTER = 2`

Callers like `dht_sync::sync_from_dht` (line 316) directly reference `SUBKEY_PROFILE`, `SUBKEY_SECURITY` etc. The `DhtSubkey` trait exists but is not used consistently — `sync_from_dht` bypasses it and calls `dht_store::load_opt` with raw subkey numbers.

**Current (leaky):**
```rust
// dht_sync.rs:316
dht_store::load_opt(&key, SUBKEY_PROFILE, password_secret, true, CompressionDomain::Structured).await
dht_store::load_opt(&key, SUBKEY_SECURITY, password_secret, true, CompressionDomain::Structured).await
```

**Better API (using DhtSubkey trait consistently):**
```rust
SyncProfile::load_from_dht(&key, password_secret).await?
SyncSecurity::load_from_dht(&key, password_secret).await?
```

The `DhtSubkey` trait already has `SUBKEY` and `DOMAIN` constants — add a default `load_from_dht` method.

---

### 3.2 `dht_store::store_unencrypted` hardcodes `CompressionDomain::Structured`

**File:** `src/veilid/dht_store.rs` — line 184

```rust
let compressed = compression::compress(data.to_vec(), Some(CompressionDomain::Structured)).await?;
```

This leaks the knowledge that "unencrypted = structured domain" into the implementation. If a caller wants unencrypted chat-domain data, they can't use this function.

**Better API:**
```rust
pub async fn store_unencrypted(key: &RecordKey, subkey: u32, data: &[u8], domain: CompressionDomain) -> Result<()>
```

---

### 3.3 `sync_queue::execute_operation` returns `anyhow::Result<()>` while rest of codebase uses `Result<()>`

**File:** `src/veilid/sync_queue.rs` — line 129

```rust
pub async fn execute_operation(&self, op: &PendingOperation) -> anyhow::Result<()>
```

The `anyhow::` prefix is explicit here but implicit everywhere else (via `use anyhow::Result`). This is a minor inconsistency but signals that this module may have been written with different conventions.

---

## 4. Missing Convenience Functions

### 4.1 `sync_from_dht` — 4-tuple return that callers always destructure the same way

**File:** `src/veilid/dht_sync.rs` — lines 308-340

**Current:**
```rust
pub async fn sync_from_dht(
    dht_key: RecordKey,
    password_secret: &SharedSecret,
) -> Result<(SyncProfile, SyncSecurity, SyncAppState, SyncPointers)>
```

Returns a 4-tuple. Every caller must destructure all four even if they only need one.

**Better API:**
```rust
pub struct SyncResult {
    pub profile: SyncProfile,
    pub security: SyncSecurity,
    pub app_state: SyncAppState,
    pub pointers: SyncPointers,
}
pub async fn sync_from_dht(dht_key: RecordKey, password_secret: &SharedSecret) -> Result<SyncResult>
```

---

### 4.2 No `DhtSubkey::load_from_dht` / `save_to_dht` default methods

**File:** `src/helpers/sync/store_trait.rs` — lines 84-93

The `DhtSubkey` trait defines `SUBKEY` and `DOMAIN` constants but provides no methods. Every implementation must repeat the same `dht_store::load_opt` + `from_automerge` / `reconcile_to_automerge` + `dht_store::store` pattern.

**Current pattern (repeated in dht_sync.rs):**
```rust
let existing = dht_store::load_opt(&key, SyncProfile::SUBKEY, &secret, true, SyncProfile::DOMAIN).await.ok().flatten();
let bytes = reconcile_to_automerge(existing.as_deref(), &profile)?;
dht_store::store(&key, SyncProfile::SUBKEY, &bytes, &secret, SyncProfile::DOMAIN).await
```

**Better API:**
```rust
pub trait DhtSubkey: Sized + Default + Reconcile + Hydrate {
    const SUBKEY: u32;
    const DOMAIN: CompressionDomain;

    async fn load_from_dht(key: &RecordKey, secret: &SharedSecret) -> Result<Option<Self>> {
        let bytes = dht_store::load_opt(key, Self::SUBKEY, secret, true, Self::DOMAIN).await?;
        bytes.map(|b| from_automerge(&b)).transpose()
    }

    async fn save_to_dht(&self, key: &RecordKey, secret: &SharedSecret, existing: Option<&[u8]>) -> Result<()> {
        let bytes = reconcile_to_automerge(existing, self)?;
        dht_store::store(key, Self::SUBKEY, &bytes, secret, Self::DOMAIN).await
    }
}
```

---

### 4.3 `sync_profile`, `sync_security`, `sync_profile_and_security` — all follow same pattern

**File:** `src/veilid/dht_sync.rs` — lines 333-402

Three nearly identical functions that:
1. Load existing from DHT
2. Reconcile with local
3. Store back

Could be a single generic function using `DhtSubkey`.

**Current:**
```rust
pub async fn sync_profile(dht_key: RecordKey, user: &User, password_secret: &SharedSecret) -> Result<()>
pub async fn sync_security(dht_key: RecordKey, user: &User, password_secret: &SharedSecret) -> Result<()>
pub async fn sync_profile_and_security(dht_key: RecordKey, user: &User, password_secret: &SharedSecret) -> Result<()>
```

**Better API:**
```rust
pub async fn sync_subkey<T: DhtSubkey + From<&User>>(dht_key: RecordKey, user: &User, secret: &SharedSecret) -> Result<()>
// sync_profile becomes: sync_subkey::<SyncProfile>(dht_key, user, secret).await
// sync_profile_and_security becomes: tokio::try_join!(sync_subkey::<SyncProfile>(...), sync_subkey::<SyncSecurity>(...))
```

---

## 5. Asymmetric APIs

### 5.1 `dht_store::create_record` vs `dht_store::close_record`

**File:** `src/veilid/dht_store.rs` — lines 113-153

**Current:**
```rust
pub async fn create_record(schema: DHTSchema) -> Result<(RecordKey, KeyPair)>
pub async fn create_record_with_keypair(schema: DHTSchema, keypair: KeyPair) -> Result<RecordKey>
pub async fn open_record(key: RecordKey, writer: Option<KeyPair>) -> Result<DHTRecordDescriptor>
pub async fn close_record(key: RecordKey) -> Result<()>
```

`create_record` returns `(RecordKey, KeyPair)` but `open_record` takes `Option<KeyPair>` and returns `DHTRecordDescriptor`. `close_record` takes just `RecordKey` but `open_record` returns a descriptor that must be manually forgotten (`std::mem::forget`).

The `open_record` / `close_record` lifecycle is unsafe — if the caller forgets to call `close_record`, the record leaks. The `with_record` helper in `sync_manager.rs` exists to solve this, but callers can still bypass it.

**Better API:**
```rust
// RAII guard pattern
pub struct DhtRecordGuard { key: RecordKey }
impl Drop for DhtRecordGuard { fn drop(&mut self) { /* close */ } }

pub async fn with_record<F, Fut, T>(key: RecordKey, keypair: Option<KeyPair>, f: F) -> Result<T>
// Already exists in sync_manager — but should be in dht_store for discoverability
```

---

### 5.2 `store_user_bytes` vs `load_user_bytes_opt` — naming asymmetry

**File:** `src/models/user/store.rs` — lines 22-30

**Current:**
```rust
pub async fn load_user_bytes_opt(username: &str) -> Result<Option<Vec<u8>>>
pub async fn store_user_bytes(username: &str, bytes: &[u8]) -> Result<()>
```

One has `_opt`, the other doesn't. The `_opt` suffix is inconsistent with `load_password_hash_opt` / `store_password_hash` (same pattern, but `store` never has `_opt`).

**Better API:** Be consistent across all pairs:
```rust
pub async fn load_user_bytes(username: &str) -> Result<Option<Vec<u8>>>
pub async fn store_user_bytes(username: &str, bytes: &[u8]) -> Result<()>
```

Drop `_opt` — returning `Option` is already clear from the type signature.

---

### 5.3 `table_store` — `store_dict` / `load_dict_opt` / `delete_dict` vs regular `store` / `load_opt` / `delete`

**File:** `src/veilid/table_store.rs` — lines 62-84

**Current:**
```rust
// Regular: requires table_name, column_count, column
pub async fn store(table_name: &str, column_count: u32, column: u32, key: &[u8], value: &[u8]) -> Result<()>
pub async fn load_opt(table_name: &str, column_count: u32, column: u32, key: &[u8]) -> Result<Option<Vec<u8>>>
pub async fn delete(table_name: &str, column_count: u32, column: u32, key: &[u8]) -> Result<()>

// Dict: no table_name, column_count, column — hardcoded
pub async fn store_dict(key: &[u8], value: &[u8]) -> Result<()>
pub async fn load_dict_opt(key: &[u8]) -> Result<Option<Vec<u8>>>
pub async fn delete_dict(key: &[u8]) -> Result<()>
```

The dict variants are convenient but the regular variants are not. Why should dict get the convenient API?

**Better API:** Provide the same convenience for all tables via the Table handle pattern (see 1.1).

---

## 6. Redundant Parameters

### 6.1 `table_store` functions — `column_count` is derivable from `table_name`

**File:** `src/veilid/table_store.rs` — lines 26-56

`column_count` is always a compile-time constant for each table. The cache already maps `table_name -> TableDB` which internally knows the column count.

**Current:**
```rust
pub async fn store(table_name: &str, column_count: u32, column: u32, key: &[u8], value: &[u8]) -> Result<()>
```

**Better API:** Store column count in the cache alongside the `TableDB` handle, or use the Table handle pattern.

---

### 6.2 `dht_sync::sync_profile` / `sync_security` — `user` parameter only used to construct the sync type

**File:** `src/veilid/dht_sync.rs` — lines 333-370

**Current:**
```rust
pub async fn sync_profile(dht_key: RecordKey, user: &User, password_secret: &SharedSecret) -> Result<()> {
    let keypair = user.keypair.clone();
    let profile = SyncProfile::from(user);
    // ...
}
```

The `user` parameter is only used for `user.keypair.clone()` and `SyncProfile::from(user)`. If `SyncProfile::from` is the only transformation, the function could take `SyncProfile` directly.

**Better API:**
```rust
pub async fn sync_profile(dht_key: RecordKey, profile: &SyncProfile, keypair: Option<KeyPair>, secret: &SharedSecret) -> Result<()>
// Or use the generic approach from 4.3
```

---

## 7. Missing Result Type Aliases

### 7.1 No module-level Result type alias — `anyhow::Result` used everywhere

**Files:** All modules

Every module imports `use anyhow::{Context, Result}` or `use anyhow::Result`. This is fine for a small codebase, but there's no domain-specific error context.

**Observation:** The codebase consistently uses `anyhow::Result<()>` for all async operations. This works but means errors lose type information — callers can't distinguish "not found" from "network error" from "serialization error" without string matching.

**Recommendation:** For a codebase of this size, `anyhow::Result` is acceptable. But consider adding a domain-specific error type for the Veilid layer:

```rust
pub type DhtResult<T> = std::result::Result<T, DhtError>;

#[derive(Debug, thiserror::Error)]
pub enum DhtError {
    #[error("record not found: {0}")]
    NotFound(String),
    #[error("network error: {0}")]
    Network(#[source] anyhow::Error),
    #[error("serialization error: {0}")]
    Serialization(#[source] anyhow::Error),
    // ...
}
```

---

### 7.2 `sync_queue::execute_operation` returns `anyhow::Result<()>` explicitly

**File:** `src/veilid/sync_queue.rs` — line 129

```rust
pub async fn execute_operation(&self, op: &PendingOperation) -> anyhow::Result<()>
```

Every other function in the codebase uses `Result<()>` (imported via `use anyhow::Result`). This one spells it out fully.

---

## 8. Module-Level Inconsistencies

### 8.1 Import ordering — inconsistent across modules

**Files:** Multiple

Some modules use:
```rust
use anyhow::{Context, Result};
```
Others use:
```rust
use anyhow::{anyhow, Context, Result, bail};
```
And `sync_queue.rs` uses:
```rust
use anyhow::{anyhow, Context};
// then returns anyhow::Result<()> explicitly
```

**Recommendation:** Standardize on `use anyhow::{Context, Result};` at minimum, adding `anyhow`/`bail` only where needed.

---

### 8.2 `dht_sync.rs` has a blank line between import groups

**File:** `src/veilid/dht_sync.rs` — line 39

```rust
use crate::USER;


use anyhow::{Context, Result};
```

Double blank line between imports is inconsistent with the rest of the codebase.

---

### 8.3 Duplicated subkey constants across modules

**Files:**
- `src/models/chat/conversation.rs:23` — `pub const CONVERSATION_SUBKEY_COUNT: u16 = 4`
- `src/models/chat/message.rs:24` — `pub const CONVERSATION_EXPECTED_SUBKEYS: u16 = 4`

These are the **same value** with **different names** in **adjacent files**. `CONVERSATION_EXPECTED_SUBKEYS` is used by `dht_sync.rs` and `conversation.rs` uses `CONVERSATION_SUBKEY_COUNT`. They should be a single constant.

**Better API:**
```rust
// In one place (e.g., conversation.rs)
pub const CONVERSATION_SUBKEY_COUNT: u16 = 4;
pub const CONVERSATION_EXPECTED_SUBKEYS: u16 = CONVERSATION_SUBKEY_COUNT;
// Or just pick one name and use it everywhere
```

---

### 8.4 `open_table` vs `open_raw` — identical behavior, different names

**File:** `src/veilid/table_store.rs` — lines 26-31

```rust
pub async fn open_table(table_name: &str, column_count: u32) -> Result<Arc<TableDB>> { ... }
pub async fn open_raw(table_name: &str, column_count: u32) -> Result<Arc<TableDB>> {
    open_table(table_name, column_count).await
}
```

`open_raw` is a direct alias for `open_table`. The naming suggests `open_raw` does something different (raw/uncompressed), but it doesn't. The only difference is in the doc comment: "for recompression."

**Better API:**
```rust
pub async fn open_table(table_name: &str, column_count: u32) -> Result<Arc<TableDB>>
// Remove open_raw entirely, or rename to clarify: open_table_for_recompression()
```

---

### 8.5 Error handling: `context()` vs direct `?` vs `map_err`

**Files:** Multiple

The codebase mixes three patterns:

1. **`.context("message")?`** — most common, good
2. **Direct `?`** — loses context: `table.store(...).await?;`
3. **`.map_err(|e| anyhow!("...: {e}"))?`** — used in `dht_sync.rs:37`, `sync_queue.rs:165`

**Example of inconsistency in dht_sync.rs:**
```rust
// Line 54: direct ?
table.store(0, username.as_bytes(), key.to_string().as_bytes()).await?;

// Line 37-38: map_err
let key = RecordKey::from_str(user.dht_key())
    .map_err(|e| anyhow!("Invalid DHT key: {e}"))?;
```

**Recommendation:** Prefer `.context()` consistently. It's the most idiomatic anyhow pattern and provides the best error chains.

---

### 8.6 `dht_context.rs` imports from `crate::user::` instead of `crate::models::user::`

**File:** `src/veilid/dht_context.rs` — lines 9-11

```rust
use crate::{
    models::user::User,
    user::{dht_secret_for_username, get_session_crypto, load_user},
};
```

`models::user::User` vs `user::dht_secret_for_username` — the `user` module is re-exported at crate root but `User` is accessed via `models::user`. Inconsistent path resolution.

**Better API:** Pick one convention. If `user` is re-exported at crate root, use it consistently:
```rust
use crate::user::{User, dht_secret_for_username, get_session_crypto, load_user};
```

---

### 8.7 `spawn` import inconsistency

**Files:** Multiple

- `dht_store.rs` imports `spawn_blocking` from `crate::helpers::encryption::spawn_blocking`
- `sync_queue.rs` imports `spawn` from `crate::helpers::spawn`
- `veilid_core.rs` imports `spawn` from `crate::helpers::spawn`

The `spawn_blocking` in `dht_store.rs` line 6 comes from `helpers::encryption`, but the canonical location is `helpers::async_utils::spawn_blocking`.

**File:** `src/veilid/dht_store.rs` — line 6
```rust
use crate::{
    helpers::{encryption::crypto_system, spawn_blocking},
```

**File:** `src/helpers/encryption.rs` — re-exports:
```rust
pub use crate::helpers::async_utils::spawn_blocking;
```

This works but is confusing — `spawn_blocking` is re-exported from `encryption` for no apparent reason.

**Better API:** Import directly from the source:
```rust
use crate::helpers::{async_utils::spawn_blocking, encryption::crypto_system};
```

---

### 8.8 `timeout` returns `Result<T, IoError>` while everything else returns `anyhow::Result`

**File:** `src/helpers/async_utils.rs`

```rust
pub async fn timeout<F, T>(duration: Duration, future: F) -> Result<T, IoError>
```

This is the only function in the codebase that returns `std::io::Result` (via `IoError`). All callers must convert: `sync_manager.rs:56` does `result.map_err(anyhow::Error::from)?`.

**Better API:**
```rust
pub async fn timeout<F, T>(duration: Duration, future: F) -> anyhow::Result<T>
```

---

## Summary

| Category | Count | Severity |
|----------|-------|----------|
| Inconsistent function signatures | 3 | Medium |
| Overly wide interfaces | 3 | High |
| Leaky abstractions | 3 | High |
| Missing convenience functions | 3 | Medium |
| Asymmetric APIs | 3 | Medium |
| Redundant parameters | 2 | Medium |
| Missing Result type aliases | 2 | Low |
| Module-level inconsistencies | 8 | Medium |

**Highest priority fixes:**
1. **Table handle pattern** (1.1, 2.3, 6.1) — eliminates the most boilerplate and prevents column-count bugs
2. **DhtSubkey default methods** (3.1, 4.2, 4.3) — eliminates repeated load/reconcile/store patterns
3. **Deduplicate conversation subkey constants** (8.3) — trivial fix, prevents future confusion
4. **`sync_queue` Result type consistency** (7.2, 3.3) — trivial fix
5. **`timeout` return type** (8.8) — trivial fix
