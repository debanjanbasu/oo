# Middleware Abstraction Plan

> **Status:** ✅ All phases complete. Superseded by [advanced-middleware-plan.md](advanced-middleware-plan.md)
> which implements the unified `SyncModel` architecture with handler registry and plugin SDK foundation.

## Executive Summary

Three high-impact changes, ordered by value-to-risk ratio:

1. **Reconcile-write helper** — extract the repeated `load_opt → reconcile → store` DHT write pattern
2. **Conversation sync preamble** — unify the common setup across `sync_conv_*` functions
3. **Multi-user sync queue** — drain ops for ALL local users, prioritizing the active one

Explicitly **do not** abstract: compression as global middleware, store locks inside `save_local`, or heavyweight session-epoch wrappers.

---

## 1. Reconcile-Write Helper (High Impact, Low Risk)

### Problem

The same 4-step pattern appears in 6+ locations:

```
open record → load_opt(subkey, secret) → reconcile_to_automerge(existing, value) → store(subkey, bytes, secret)
```

**Found in:** `DhtSyncable::sync_to_dht`, `DhtSubkey::write_to`, `IdentityContext::sync_pointers`, `sync_conv_feed`, `sync_conv_manifest`, `sync_conv_roster`

### Solution

Two helpers in `src/veilid/store.rs` (or a new `src/veilid/automerge_ops.rs`):

```rust
/// Reconcile-write to an already-open record. Caller manages open/close lifecycle.
pub async fn reconcile_write_open<T: autosurgeon::Reconcile>(
    key: &RecordKey,
    subkey: u32,
    secret: &SharedSecret,
    force_refresh: bool,
    value: &T,
) -> Result<()> {
    let existing = load_opt(key, subkey, secret, force_refresh, CompressionDomain::Structured).await?;
    let bytes = reconcile_to_automerge(existing.as_deref(), value)?;
    store(key, subkey, &bytes, secret).await
}

/// Reconcile-write with automatic record lifecycle (open → write → close).
pub async fn reconcile_write<T: autosurgeon::Reconcile>(
    key: RecordKey,
    keypair: Option<KeyPair>,
    subkey: u32,
    secret: &SharedSecret,
    force_refresh: bool,
    value: &T,
) -> Result<()> {
    let secret = secret.clone();
    sync_manager::with_record(key, keypair, |k| async move {
        reconcile_write_open(&k, subkey, &secret, force_refresh, value).await
    }).await
}
```

### Refactor Targets

| Current code | After |
|---|---|
| `DhtSyncable::sync_to_dht` (10 lines) | `reconcile_write(key, Some(kp), Self::SUBKEY, secret, false, self)` |
| `DhtSubkey::write_to` (12 lines) | `reconcile_write(key, keypair, Self::SUBKEY, secret, false, self)` |
| `IdentityContext::sync_pointers` (14 lines) | `reconcile_write(key, Some(kp), 4, secret, true, &pointers)` |
| `sync_conv_manifest` body | `reconcile_write_open(&key, SUBKEY_MANIFEST, &secret, false, &conv.manifest)` |
| `sync_conv_roster` body | `reconcile_write_open(&key, SUBKEY_ROSTER, &secret, false, &conv.roster)` |

### Compression Domain

All Automerge-typed writes use `CompressionDomain::Structured`. This is invariant — no Automerge data uses `Plain`. So the helper hardcodes it. Raw blob writes (`store_unencrypted`, `store_encrypted_no_dict`) keep their explicit APIs.

### Migration Steps

1. Add `reconcile_write_open` + `reconcile_write` to `src/veilid/store.rs`
2. Refactor `DhtSubkey::write_to` → call `reconcile_write`
3. Refactor `DhtSyncable::sync_to_dht` → call `reconcile_write`
4. Refactor `IdentityContext::sync_pointers` → call `reconcile_write`
5. Refactor `sync_conv_manifest`, `sync_conv_roster` → use `reconcile_write_open` inside `with_record`
6. `sync_conv_feed` keeps `with_record` wrapper (2 subkey writes in one open/close cycle)

---

## 2. Conversation Sync Preamble (Medium Impact, Low Risk)

### Problem

All 4 `sync_conv_*` functions duplicate: parse target_key → load LocalConversation → resolve conversation secret. This is already partially extracted as `conv_sync_preamble` but only used by 3 of 4 functions.

### Solution

Promote `conv_sync_preamble` return type to a named struct and ensure all conv sync functions use it:

```rust
pub(crate) struct ConvSyncCtx {
    pub record_key: RecordKey,
    pub conv: LocalConversation,
    pub secret: SharedSecret,
}
```

Each sync function becomes 3-5 lines:

```rust
pub async fn sync_conv_manifest(op: &PendingOperation, ctx: &IdentityContext) -> Result<()> {
    let c = conv_sync_preamble(op, "ConvManifestSync", ctx).await?;
    sync_manager::with_record(c.record_key, Some(ctx.keypair.clone()), |key| async move {
        store::reconcile_write_open(&key, SUBKEY_MANIFEST, &c.secret, false, &c.conv.manifest).await
    }).await
}
```

### Why NOT unify with DhtSyncable

Conversation sync differs from identity sync in fundamental ways:

| Aspect | Identity (DhtSyncable) | Conversation |
|---|---|---|
| Secret source | Password-derived (one per user) | Per-conversation key |
| Record type | DFLT (single writer) | SMPL (multi-writer) |
| Local storage | Per-type TableDB table | Unified LocalConversation |
| Subkey mapping | Fixed per type | Dynamic per member index |
| Target key | Implicit (user's dht_key) | Explicit (op.target_key) |

Forcing these into one trait would make the abstraction worse.

---

## 3. Multi-User Sync Queue (High Impact, Medium Risk)

### Problem

`process_queue` currently:
- Captures `session::current_epoch()` at start
- Breaks the loop if session changes (logout/login)
- This means non-active users' ops sit in TableDB until they log in

### Solution

The queue should be a **durable background worker**, not a session-scoped task.

#### Changes to `process_queue`

```rust
pub async fn process_queue(&self) {
    let (is_attached, public_internet_ready) = { /* ... same ... */ };
    if !should_process_queue(is_attached, public_internet_ready) { return; }
    if IS_PROCESSING.swap(true, Ordering::SeqCst) { return; }

    let _guard = ProcessingGuard;
    mark_sync_processing_started();
    refresh_sync_status().await;

    let ops = pending_ops::list_pending().await.unwrap_or_default();
    let now = now_epoch_millis();

    // Split into ready vs future
    let split_idx = ops.partition_point(|op| op.scheduled_at <= now);
    let (ready, future) = ops.split_at(split_idx);

    // Schedule wake for earliest future op
    if let Some(first_future) = future.first() {
        self.schedule_wake_if_earlier(first_future.scheduled_at);
    }

    // Prioritize active user's ops
    let active_username: Option<Arc<str>> = USER.with(|u| u.as_ref().map(|u| u.username_arc()));
    let (active_ops, other_ops): (Vec<_>, Vec<_>) = ready.iter().partition(|op| {
        active_username.as_deref() == Some(op.username.as_ref())
    });

    // Process active user first, then others
    for op in active_ops.into_iter().chain(other_ops) {
        if let Err(e) = self.execute_operation(op).await {
            // ... existing retry/DLQ logic (unchanged) ...
        } else {
            // ... existing remove logic (unchanged) ...
        }
    }
}
```

#### Credential Resolution for Inactive Users

`IdentityContext::for_user(username)` already:
1. Loads user from local DB (works for any stored user)
2. Gets keypair from session crypto OR user.runtime.keypair
3. Gets DHT secret from session crypto OR derives from stored password hash

**Key concern:** For inactive users, `get_session_crypto(username)` returns `None` (session crypto only exists for logged-in user). The fallback paths must work:

- **Keypair:** Loaded from `user.runtime.keypair` (persisted in local DB)
- **DHT secret:** `dht_secret_for_username` falls back to loading from TableDB

If either is unavailable (e.g., keypair was cleared on logout), `for_user` returns an error. The queue treats this as a retriable failure with backoff — not a dead-letter. This is correct because the user may log in later and restore these.

#### Session Epoch — Where It Still Matters

Remove epoch checks from the drain loop itself. Keep them ONLY in:
- `handle_dht_change` (identity watcher) — prevents stale writes to `USER` signal
- `spawn_trainer` — prevents training after logout
- UI-visible signal updates

The queue's `execute_operation` already operates on persisted data keyed by `op.username`, not on the `USER` signal. It's inherently session-independent.

#### Edge Case: CreateIdentity

`create_identity` writes to `USER` signal. For multi-user queue, gate that signal write on whether the op's username matches the active user:

```rust
let active_username = USER.with(|u| u.as_ref().map(|u| u.username_arc()));
if active_username.as_deref() == Some(op.username.as_ref()) {
    USER.with_mut(|u| { /* update dht_key */ });
}
```

---

## What NOT to Abstract

### A. Compression as Global Middleware

**Current state is already good.** `store.rs` handles compression transparently. Callers don't need to think about zstd level, dictionary version, or versioned headers.

The only "selection" callers make is `CompressionDomain`, which maps to:
- `Structured` = dictionary-compressed + AEAD encrypted (all Automerge data)
- `Plain` = plain zstd, no dictionary (keypair blobs, dict blobs, key rings)

This is a meaningful semantic choice, not boilerplate. Making it implicit would hide important behavior differences.

### B. Store Locks Inside save_local

**This creates false safety.** The lock must cover the entire critical section:

```rust
let _guard = lock_store(key).await;
let mut data = T::load_local(key).await?;
data.mutate(...);
data.save_local(key).await?;
```

If you put the lock only inside `save_local`, the race has already happened. The right future abstraction (if needed) is:

```rust
pub async fn mutate_and_enqueue<T: DhtSyncable>(
    ctx: &UserCtx,
    f: impl FnOnce(&mut T),
) -> Result<()> {
    let _guard = lock_store(ctx.storage_key()).await;
    let mut data = T::load_local(ctx.storage_key()).await?;
    f(&mut data);
    data.save_local_then_enqueue(ctx).await
}
```

But this only makes sense when you have 3+ call sites for the same pattern. Today, each mutation site has unique business logic that doesn't fit a simple closure.

### C. Session Epoch Wrappers

The current `session::current_epoch()` + `session::is_current(epoch)` pattern is already minimal. Tasks that need epoch checks need them at different async boundaries with different bailout logic. A generic wrapper can't capture this variation.

---

## Dependency Graph

```
Phase 1 (independent):
  ├── reconcile_write helper (store.rs)
  └── ConvSyncCtx struct (chat/record.rs)

Phase 2 (depends on Phase 1):
  ├── Refactor DhtSubkey::write_to → reconcile_write
  ├── Refactor DhtSyncable::sync_to_dht → reconcile_write
  ├── Refactor sync_pointers → reconcile_write
  └── Refactor sync_conv_* → reconcile_write_open + ConvSyncCtx

Phase 3 (independent of Phase 1-2):
  └── Multi-user queue scheduling
      ├── Remove session epoch from drain loop
      ├── Add active-user prioritization
      └── Guard USER signal writes by username match
```

Phase 1 and Phase 3 can proceed in parallel. Phase 2 depends on Phase 1.

---

## Future Signals (When to Re-evaluate)

Reach for more complex abstractions only when:
- A **third sync family** emerges beyond identity-child and conversations
- **Multiple storage codecs** are needed for structured types
- Queue size grows large enough that a single ordered drain is too coarse
- Session invalidation logic spreads to 5+ new modules
