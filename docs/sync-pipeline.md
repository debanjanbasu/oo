# Sync Pipeline Architecture

## Overview

The sync pipeline implements **offline-first synchronization**: all mutations save locally first, then enqueue a `PendingOperation` for background DHT sync. No code path writes directly to DHT — every mutation flows through the queue.

```
local save → enqueue (TableDB) → notify → drain loop → DhtContext dispatch → DHT write
```

## Key Files

| File | Purpose |
|------|---------|
| `src/queue/pending_ops.rs` | Queue persistence, dedup indexes, dead letter queue |
| `src/queue/sync_queue.rs` | Background drain loop with retry and backoff |
| `src/queue/context.rs` | `DhtContext` — bundles record key, keypair, secret, user for sync |
| `src/queue/orchestrator.rs` | System state machine (network status gating) |
| `src/helpers/sync/store_trait.rs` | `DhtSyncable` trait providing `save_local_then_enqueue()` |
| `src/veilid/sync_manager.rs` | `with_record` — opens/closes DHT records with 30s timeout |
| `src/veilid/dht_sync/identity.rs` | Identity-specific automerge reconciliation |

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

### 5. DhtContext Construction

Built once per operation via `DhtContext::for_user()`. Resolves:

- User's DHT record key
- Keypair (from session crypto or stored encrypted keypair)
- Encryption secret (derived from password)
- Username

All sync methods are implemented on `DhtContext`.

### 6. Operation Dispatch

`SyncQueue::execute_operation` maps `OpType` to `DhtContext` methods:

| OpType | DhtContext Method | Notes |
|--------|-------------------|-------|
| `Profile` | `sync_subkey::<SyncProfile>()` | Automerge reconcile with DHT |
| `Security` | `sync_subkey::<SyncSecurity>()` | Automerge reconcile with DHT |
| `ProfileAndSecurity` | parallel `sync_subkey` via `tokio::try_join!` | Both subkeys in one op |
| `Totp` | `sync_child::<T>()` | Resolves child record key first |
| `Chat` / `ChatContacts` | `sync_child::<T>()` | Child record resolution |
| `FeedMessages` | `sync_feed_messages()` | Writes message page + feed meta |
| `ManifestSync` | `sync_manifest()` | Writes to manifest DHT record |
| `RosterSync` | `sync_roster()` | Writes to manifest DHT record |
| `Keypair` | writes encrypted keypair blob | Direct subkey write |
| `Pointers` | `sync_subkey` for `SyncPointers` | Registry subkey 4 |
| `DictPublish` | publishes trained dictionaries | Compression dictionaries |
| `CreateIdentity` | creates DFLT(16) identity record | One-time setup |
| `Directory` | creates username→key mapping | One-time setup |
| `ReencryptSubkeys` | re-encrypts all subkeys | Password change |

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

### `sync_feed_messages`

1. Creates head page record if it doesn't exist.
2. Writes page data (serialized messages) to the page record.
3. Updates feed meta (message count, latest timestamp) on the participant feed record.

### `sync_manifest` / `sync_roster`

Writes directly to the manifest DHT record's subkeys (subkey 0 for manifest, subkey 1 for roster).

## Important Invariants

- **All writes go through `with_record`**: DHT record open/close lifecycle is managed centrally with a 30s timeout.
- **`is_current()` check**: Prevents squashed ops from persisting stale error state — if an op was replaced while it was being processed, its error result is discarded.
- **`ProcessingGuard`**: RAII guard ensures `IS_PROCESSING` resets even on panic.
- **`scheduled_at` field**: Enables future-scheduled retries without busy-waiting. The drain loop sleeps until the next scheduled op.
- **Network gating**: Queue only drains when `is_attached && public_internet_ready`.

## How to Add a New Sync Operation Type

1. **Add the `OpType` variant** in the `OpType` enum (in `pending_ops.rs` or wherever it's defined).

2. **Implement the `DhtContext` method** in `src/queue/context.rs`. Follow existing patterns:
   - For a new identity subkey: implement like `sync_subkey::<YourType>()`.
   - For a new child record: implement like `sync_child::<YourType>()`.
   - For a new conversation-related op: implement a dedicated method.

3. **Add the dispatch arm** in `SyncQueue::execute_operation` (`sync_queue.rs`). Map your new `OpType` to the `DhtContext` method.

4. **Decide on squashing**: Chat-like ops (each instance is unique) should be excluded from squashing. Most other ops should squash — only the latest state matters.

5. **Enqueue from your mutation site**: Call `enqueue_user_sync(username, dht_key, YourOpType, payload)` from `models/user/sync.rs`, or `enqueue_with_target` if the op targets a specific DHT record (e.g., conversation records).

6. **Update docs**: Add your new `OpType` to the dispatch table above and to the DHT Record Structure in `README.md` if it uses a new subkey or child record.
