# Sync Pipeline Architecture

## Overview

The sync pipeline implements **offline-first synchronization**: all mutations save locally first, then enqueue a `PendingOperation` for background DHT sync. No code path writes directly to DHT — every mutation flows through the queue.

```
local save → enqueue (TableDB) → notify → drain loop → IdentityContext / chat_record dispatch → DHT write
```

## Key Files

| File | Purpose |
|------|---------|
| `src/sync/pending_ops.rs` | Queue persistence, dedup indexes, dead letter queue |
| `src/sync/queue.rs` | Background drain loop with retry and backoff |
| `src/identity/context.rs` | `IdentityContext` — bundles record key, keypair, secret, user for sync |
| `src/sync/orchestrator.rs` | System state machine (network status gating) |
| `src/helpers/sync/store_trait.rs` | `DhtSyncable` trait providing `save_local_then_enqueue()` |
| `src/veilid/sync_manager.rs` | `with_record` — opens/closes DHT records with 30s timeout |
| `src/identity/record.rs` | Identity-specific automerge reconciliation |
| `src/chat/record.rs` | Conversation sync functions (`sync_conv_feed`, `sync_conv_manifest`, etc.) |

## Flow in Detail

### 1. Local Save

A model calls `save_local_then_enqueue()` from the `DhtSyncable` trait (`helpers/sync/store_trait.rs`). This:

1. Serializes and saves the model to TableDB (local storage).
2. Creates a `PendingOperation` with a monotonic sequence number.
3. Calls `enqueue()` to persist the operation.

### 2. Enqueue

`pending_ops::enqueue()` persists the op to TableDB and inserts it into an in-memory `BTreeSet` index sorted by `(scheduled_at, sequence_number, id)` for ordered processing.

**Squashing**: For most op types (all except Chat), if an op with the same `(username, OpType)` already exists, the old op is replaced — the new op inherits the old op's sequence number to preserve ordering. This prevents redundant syncs when rapid mutations happen (e.g., user edits profile name three times in a row → only the last version syncs).

Chat ops are never squashed since each message is unique.

The dedup index maps `(username, OpType) → op_id`. On collision, the old op is removed from both the `BTreeSet` and TableDB.

### 3. Notify

`sync_queue::notify_sync()` wakes the background processor via `tokio::sync::Notify`.

### 4. Drain Loop

`sync_queue::start_background_processor` runs a loop that:

1. Waits on the `Notify` signal.
2. Checks network gating: only processes when `is_attached && public_internet_ready`.
3. Pops ops one at a time from the `BTreeSet` (ordered by scheduled time, then sequence number).
4. Executes each op via `SyncQueue::execute_operation`.
5. Uses a `recheck` flag — if new work arrives during processing, another drain cycle runs immediately after.

A `ProcessingGuard` ensures the `IS_PROCESSING` flag resets even on panic.

### 5. IdentityContext Construction

Built once per operation via `IdentityContext::for_user()`. Resolves:

- User's DHT record key
- Keypair (from session crypto or stored encrypted keypair)
- Encryption secret (derived from password)
- Username

Identity sync methods are implemented on `IdentityContext`. Conversation sync functions are standalone in `chat/record.rs` and receive the context as a parameter.

### 6. Operation Dispatch

`SyncQueue::execute_operation` maps `OpType` to `SyncQueue` methods, `IdentityContext` methods, or `chat_record` functions:

| OpType | Method / Function | Notes |
|--------|-------------------|-------|
| `AppState` | early return `Ok(())` | No DHT write needed |
| `Directory` | `self.sync_directory(op)` | Username→key mapping (on `SyncQueue`) |
| `CreateIdentity` | `self.create_identity(op)` | Creates DFLT(16) identity record (on `SyncQueue`) |
| `Profile` | `ctx.sync_subkey::<SyncProfile>()` | Automerge reconcile with DHT |
| `Security` | `ctx.sync_subkey::<SyncSecurity>()` | Automerge reconcile with DHT |
| `ProfileAndSecurity` | `ctx.sync_profile_and_security()` | Both subkeys in one op |
| `Pointers` | `ctx.sync_pointers(&op.payload)` | Registry subkey 4 |
| `Totp` | `ctx.sync_child::<TotpTokenList>()` | Resolves child record key first |
| `Chat` | `ctx.sync_child::<ConversationIndex>()` | Child record resolution |
| `ChatContacts` | `ctx.sync_child::<ContactList>()` | Child record resolution |
| `Keypair` | `ctx.write_keypair()` | Encrypted keypair blob |
| `ReencryptSubkeys` | `self.reencrypt_subkeys(op, &ctx)` | Password change (on `SyncQueue`) |
| `DictPublish` | `ctx.publish_dicts()` | Compression dictionaries |
| `ConvFeedSync` | `chat_record::sync_conv_feed(op, &ctx)` | Writes head page + feed meta to SMPL record |
| `ConvManifestSync` | `chat_record::sync_conv_manifest(op, &ctx)` | Writes manifest owner subkey |
| `ConvRosterSync` | `chat_record::sync_conv_roster(op, &ctx)` | Writes roster owner subkey |
| `ConvKeyRingSync` | `chat_record::sync_conv_key_ring(op, &ctx)` | Writes key ring owner subkey |

All DHT writes go through `sync_manager::with_record`, which opens/closes the DHT record around the operation with a 30-second timeout.

### 7. Retry

Failed ops:

1. Increment `attempts` counter.
2. Get exponential backoff: `2^attempts × 1000ms`, capped at 1 hour.
3. `scheduled_at` is set to the future retry time.
4. The queue's next wake time accounts for the earliest scheduled op — no busy-waiting.

### 8. Dead Letter Queue (DLQ)

After 5 failures (`MAX_RETRIES`), ops move to the dead letter queue (persisted in TableDB). Users can retry or dismiss dead-lettered ops from the UI.

## Sync Methods

### `sync_subkey<T>`

1. Opens DHT record via `with_record`.
2. Loads existing value from DHT subkey.
3. Loads local value from TableDB.
4. Reconciles via automerge (CRDT merge).
5. Writes merged result back to DHT.

### `sync_child<T>`

1. Resolves child record key via `resolve_child_key_for::<T>()` (looks up Registry at subkey 4).
2. Loads local model from TableDB.
3. Calls `sync_to_dht` on the child record.
4. On schema validation failure (stale/corrupt record), clears cached pointer so the next attempt re-resolves.

### Conversation Sync Functions (`chat/record.rs`)

Standalone functions that take `(op, &ctx)` and handle conversation-specific DHT writes:

- **`sync_conv_feed`**: Loads feed data from `local_store`, serializes, and writes head page + feed meta to the member's subkeys in the SMPL record via `with_record`.
- **`sync_conv_manifest`**: Loads manifest from `local_store` and writes to manifest owner subkey.
- **`sync_conv_roster`**: Loads roster from `local_store` and writes to roster owner subkey.
- **`sync_conv_key_ring`**: Loads key ring from `local_store` and writes to key ring owner subkey.

## Important Invariants

- **All writes go through `with_record`**: DHT record open/close lifecycle is managed centrally with a 30s timeout.
- **`is_current()` check**: Prevents squashed ops from persisting stale error state — if an op was replaced while it was being processed, its error result is discarded.
- **`ProcessingGuard`**: RAII guard ensures `IS_PROCESSING` resets even on panic.
- **`scheduled_at` field**: Enables future-scheduled retries without busy-waiting. The drain loop sleeps until the next scheduled op.
- **Network gating**: Queue only drains when `is_attached && public_internet_ready`.

## How to Add a New Sync Operation Type

1. **Add the `OpType` variant** in the `OpType` enum (in `pending_ops.rs` or wherever it's defined).

2. **Implement the sync method or function**:
   - For identity ops: add a method on `IdentityContext` in `src/identity/context.rs` (e.g., `sync_subkey::<YourType>()` or `sync_child::<YourType>()`).
   - For conversation ops: add a standalone function in `src/chat/record.rs` taking `(op, &ctx)`.

3. **Add the dispatch arm** in `SyncQueue::execute_operation` (`src/sync/queue.rs`). Map your new `OpType` to the appropriate method or function.

4. **Decide on squashing**: Chat-like ops (each instance is unique) should be excluded from squashing. Most other ops should squash — only the latest state matters.

5. **Enqueue from your mutation site**: Call `enqueue_user_sync(username, dht_key, YourOpType, payload)` from `models/user/sync.rs`, or `enqueue_with_target` if the op targets a specific DHT record (e.g., conversation records).

6. **Update docs**: Add your new `OpType` to the dispatch table above and to the DHT Record Structure in `README.md` if it uses a new subkey or child record.
