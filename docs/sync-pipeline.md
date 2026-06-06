# Sync Pipeline Architecture

## Overview

The sync pipeline implements **offline-first synchronization**: all mutations save locally first, then enqueue a `PendingOperation` for background DHT sync. No code path writes directly to DHT — every mutation flows through the queue.

```
local save → enqueue (TableDB) → notify → drain loop → IdentityContext / chat_record dispatch → DHT write
```

## Local-first boundary

- **Durable state** (user/profile/security/app state, contacts, conversations, TOTP, dictionaries) must follow the queue pipeline above.
- **Ephemeral control-plane signals** (typing/read/new-data nudges) may use direct peer signaling and are explicitly non-durable accelerators.
- If a flow needs durable remote convergence, it must enqueue an operation even when a fast-path network call exists.

## Key Files

| File | Purpose |
|------|---------|
| `src/sync/pending_ops/mod.rs` | Queue facade (public API), dedup indexes, dead-letter orchestration |
| `src/sync/pending_ops/indexes.rs` | In-memory indexes (`pending`, `pending_by_id`, `dead_letter`, dedup maps) |
| `src/sync/pending_ops/storage.rs` | TableDB persistence/load helpers + stale rewrite hooks |
| `src/sync/queue.rs` | Background drain orchestration (network gate, wake scheduling, dispatch loop) |
| `src/sync/queue_policy.rs` | Queue policy: `OpFamily` enum, `LaneKey`, `MAX_CONCURRENT_LANES`, ready window, active-user prioritization, retry/dead-letter decisions |
| `src/user/identity_context.rs` | `IdentityContext` — bundles record key, keypair, secret, user for sync |
| `src/sync/orchestrator.rs` | System state machine (network status gating) |
| `src/storage/store_trait.rs` | `CrdtModel` trait + dual-format storage (`load_local`, `save_local`, `save_and_enqueue`, `pull_and_merge`) with auto-compaction |
| `src/storage/snapshots.rs` | Snapshot archive, compaction, retention policy, time-travel API |
| `src/storage/sync_status.rs` | `SYNC_STATUS` (`Idle` / `Processing` / `Drained`) for queue visibility |
| `src/storage/training_status.rs` | `TRAINING_STATUS` for dictionary training lifecycle |
| `src/storage/upgrade_status.rs` | `UPGRADE_STATUS` for recompression migration progress |
| `src/storage/automerge.rs` | Core automerge ops: `reconcile_doc`, `from_automerge`, `merge_docs`, `merge_and_hydrate` |
| `src/sync/handler.rs` | Dynamic handler registry — `dispatch()` replaces `execute_operation` match arm |
| `src/sync/init.rs` | Handler registration — `register_all_handlers()` + `collect_*` group helpers |
| `src/sync/system_ops.rs` | System sync handlers: `sync_app_state`, `sync_directory` |
| `src/user/sync_ops.rs` | Identity sync handlers: `create_identity`, `reencrypt_subkeys` |
| `src/sync/mutate.rs` | Unified mutation API: `mutate()` |
| `src/components/overlays/activity_bar.rs` | Compact network/sync/training/recompression status indicator |
| `src/components/overlays/activity_modal.rs` | Queue + dead-letter + background task detail surface |
| `src/veilid/sync_manager.rs` | `with_record` — opens/closes DHT records with 30s timeout |
| `src/user/record.rs` | Identity record CRUD, child record resolution, and pointer reconciliation |
| `src/chat/record/mod.rs` | Conversation record facade + shared subkey helpers/constants |
| `src/chat/record/bootstrap.rs` | Local conversation build + DHT bootstrap (`ConvRecordCreate`) |
| `src/chat/record/feed_sync.rs` | Feed/meta sync + archive rotation + owner-subkey sync |
| `src/chat/record/hydration.rs` | Conversation hydration + failed-hydration retry tracking |
| `src/chat/record/sync_ctx.rs` | Shared sync preamble/context helpers for conversation ops |

## Flow in Detail

### 1. Local Save

A model calls `save_and_enqueue()` from `storage/store_trait.rs`. This:

1. Serializes the model to **dual-format** local storage (Cap'n Proto snapshot + automerge doc).
2. Triggers auto-compaction if the automerge doc exceeds 16 KB (see [Dual-Format Storage & Auto-Compaction](#dual-format-storage--auto-compaction)).
3. Creates a `PendingOperation` with a monotonic sequence number.
4. Calls `enqueue()` to persist the operation.

Steps 1–2 (save) and 3–4 (enqueue) execute **sequentially** — save completes before enqueue begins.

### 2. Enqueue

`pending_ops::enqueue()` persists the op to TableDB and inserts it into an in-memory `BTreeSet` index sorted by `(scheduled_at, sequence_number, id)` for ordered processing.

**Squashing**: For most op types (all except Chat), every enqueue keeps its freshly assigned `id` and `sequence_number`. The dedup key `(username, OpType, target_key)` atomically hands ownership to the newest pending row, so rapid local edits still collapse to one latest-write sync without reusing queue identity.

Chat ops are never squashed since each message is unique.

On collision, the previous owner is removed from the in-memory `BTreeSet` / `pending_by_id` / dedup indexes and is best-effort deleted from TableDB. If an older row survives a crash or partial transition, `init_indexes()` self-heals by keeping the newest pending-or-DLQ owner for that dedup key and pruning stale duplicates.

### 3. Notify

`sync_queue::notify_sync()` wakes the background processor via `tokio::sync::Notify`.

### 4. Drain Loop

`sync_queue::start_background_processor` runs a **lane-based parallel** drain loop:

1. Waits on the `Notify` signal.
2. Checks network gating: only processes when `is_attached && public_internet_ready`.
3. Reads pending ops, groups them by `LaneKey` (derived from `OpFamily` + target), and dispatches up to `MAX_CONCURRENT_LANES` lanes concurrently via `JoinSet`.
4. Just before `handler::dispatch()`, each op re-checks currentness/version (`id` + `sequence_number` ownership). Replaced rows short-circuit before any stale DHT side effects can run.
5. **Per-lane ordering is preserved** (ops within a lane execute sequentially). **Cross-lane execution is concurrent** (e.g., profile sync and conversation sync run in parallel).
6. Uses a `recheck` flag — if new work arrives during processing, another drain cycle runs immediately after.

Lane assignment uses `OpFamily` (from `queue_policy.rs`): `Identity`, `Conversation`, `System`, etc. Each family + target key produces a unique `LaneKey`.

A `ProcessingGuard` ensures the `IS_PROCESSING` flag resets even on panic.

### 5. Handler Context Construction

The drain loop calls `handler::dispatch(op)` which looks up the registered handler by `OpType`. Each handler declares a `CtxRequirement`:

- **`CtxRequirement::None`** — handler runs with no identity context (e.g., system handlers like `sync_directory`).
- **`CtxRequirement::Identity`** — dispatch builds an `OpExecCtx { identity: Some(IdentityContext::for_user(&op.username).await?) }` before invoking the handler.

`IdentityContext::for_user()` resolves:

- User's DHT record key
- Keypair (from session crypto, in-memory `User::runtime.keypair`, or the stored encrypted keypair blob — last fallback requires "remember me" to be active on this device so the password hash is persisted locally)
- Encryption secret (derived from password)
- Username

Handlers access identity methods via `ctx.identity()?`, which unwraps the `Option<IdentityContext>` from `OpExecCtx`. Conversation sync functions are standalone in `chat/record.rs` and receive the context as a parameter.

### 6. Operation Dispatch

Dispatch uses a **handler registry** (`sync/handler.rs`) instead of a monolithic match arm. At startup, `register_all_handlers()` in `sync/init.rs` populates the registry. The drain loop calls `handler::dispatch(&op)` which looks up the handler by `OpType`.

**Handler groups** (internal `collect_*` functions called from `register_all_handlers()`):

- **Identity handlers** (`collect_identity_handlers`) — profile/security/app-state/pointers/keypair/dictionary + re-encryption paths.
- **Child-record handlers** (`collect_child_handlers`) — `Totp`, `Chat`, and `ChatContacts` call `ctx.sync_child_crdt::<T>()`.
- **Conversation handlers** (`collect_conv_handlers`) — `sync_conv_feed`, `sync_conv_manifest`, `sync_conv_roster`, `sync_conv_key_ring`.
- **System handlers** (`collect_system_handlers`) — `sync_directory` + `create_identity` free functions.

| OpType | Handler | Notes |
|--------|---------|-------|
| `AppState` | `sync_app_state(id)` | Identity-context handler in `sync/system_ops.rs`: loads local `AppState`, maps to `SyncAppState`, writes to identity subkey 2 via `DhtSubkey::write_to()` |
| `Directory` | `system_ops::sync_directory(op)` | Free function in `sync/system_ops.rs` |
| `CreateIdentity` | `sync_ops::create_identity(op)` | Free function in `user/sync_ops.rs` |
| `Profile` | `ctx.sync_subkey::<SyncProfile>()` | Automerge reconcile with DHT |
| `Security` | `ctx.sync_subkey::<SyncSecurity>()` | Automerge reconcile with DHT |
| `ProfileAndSecurity` | `tokio::try_join!(sync_subkey::<SyncProfile>, sync_subkey::<SyncSecurity>)` | Both subkeys in one op |
| `Pointers` | `ctx.sync_pointers(&op.payload)` | Registry subkey 4 |
| `Totp` | `ctx.sync_child_crdt::<TotpTokenList>()` | Child record via `CrdtModel` |
| `Chat` | `ctx.sync_child_crdt::<ConversationIndex>()` | Child record via `CrdtModel` |
| `ChatContacts` | `ctx.sync_child_crdt::<ContactList>()` | Child record via `CrdtModel` |
| `Keypair` | `ctx.write_keypair()` | Encrypted keypair blob |
| `ReencryptSubkeys` | `sync_ops::reencrypt_subkeys(op, &ctx)` | Free function in `user/sync_ops.rs` |
| `DictPublish` | `ctx.publish_dicts()` | Compression dictionaries |
| `ConvFeedSync` | `chat_record::sync_conv_feed(op, &ctx)` | Writes head page + feed meta to SMPL record |
| `ConvManifestSync` | `chat_record::sync_conv_manifest(op, &ctx)` | Writes manifest owner subkey |
| `ConvRosterSync` | `chat_record::sync_conv_roster(op, &ctx)` | Writes roster owner subkey |
| `ConvKeyRingSync` | `chat_record::sync_conv_key_ring(op, &ctx)` | Writes key ring owner subkey |
| `ConvInviteSignal` | `send_signal(target, signal)` | Retries invite delivery with 1m-base / 2hr-cap backoff |

All DHT writes go through `sync_manager::with_record`, which opens/closes the DHT record around the operation with a 30-second timeout.

### 7. Retry

Failed ops (via `queue_policy::retry_decision`):

1. Increment `attempts` counter.
2. Get exponential backoff via `queue_policy::retry_params(op_type)`:
    - **Default**: `2^attempts × 1s`, capped at 1 hour, 5 max retries.
    - **`ConvInviteSignal`**: `2^attempts × 1min`, capped at 2 hours, **indefinite retries** (`max_retries == 0`). Invites keep retrying until delivered or manually dismissed.
3. `scheduled_at` is set to the future retry time.
4. The queue's next wake time accounts for the earliest scheduled op — no busy-waiting.

### 8. Dead Letter Queue (DLQ)

After 5 failures (`MAX_RETRIES`), ops move to the dead letter queue. The transition is **store-first**: `store_dead_letter` persists the DLQ entry, then `delete_pending` removes the original op. If the delete leg fails, the runtime still de-indexes the pending row and relies on `init_indexes()` to prune the duplicate on restart, preventing replay. Users can retry or dismiss dead-lettered ops from the UI (including bulk `dismiss_all` / `retry_all` actions).

Dead-letter retry refuses to overwrite a newer pending owner for the same dedup key. In that case the stale DLQ row is discarded (and any displaced same-id pending row is cleaned up) instead of resurrecting older state over the replacement. If the stale row cannot be deleted immediately, the queue persists a row-cleanup marker in that column so restart rebuild drops the residue instead of reviving it. Likewise, successful completion deletes lingering same-id pending + dead-letter residue together, and falls back to a durable completion marker if final cleanup cannot finish atomically.

### Queue/Training/Upgrade Status Signals

Three global signals provide live operational status to `ActivityBar` and `ActivityModal`:

- `SYNC_STATUS` (`storage/sync_status.rs`) tracks queue phase + pending/dead-letter counts.
- `TRAINING_STATUS` (`storage/training_status.rs`) tracks dictionary training lifecycle.
- `UPGRADE_STATUS` (`storage/upgrade_status.rs`) tracks recompression migration progress.

`SYNC_STATUS` refresh is now intentionally **coalesced** for drain-owned mutations: `process_queue()` refreshes once when a drain starts, `ProcessingGuard::drop()` refreshes once when it finishes, and per-op bookkeeping inside `complete()` / `move_to_dead_letter()` no longer rewrites the signal after every row transition. Direct/manual queue mutations that are not followed by the guard (`enqueue`, single/bulk DLQ retry, single/bulk DLQ dismiss, startup rebuild, account cleanup) still refresh immediately.

## Sync Methods

### `sync_subkey<T>`

1. Opens DHT record via `with_record`.
2. Loads existing value from DHT subkey.
3. Loads local value from TableDB.
4. Reconciles via automerge (CRDT merge).
5. Writes merged result back to DHT.

### `sync_child_crdt<T>`

1. Resolves child record key via `resolve_child_key_for_id()` (looks up Registry at subkey 4 using `T::feature_id()` and `T::CHILD_SUBKEYS`).
2. Loads local `CrdtModel` from TableDB via `load_local::<T>()`.
3. Calls `reconcile_write` on the child record (loads existing DHT doc, reconciles local state into it, writes back).
4. On schema validation failure (stale/corrupt record), clears cached pointer so the next attempt re-resolves.

> **Note:** The inbound path is `pull_and_merge()` in `storage/store_trait.rs`, which loads the remote automerge doc from DHT, merges via `doc.merge()`, and saves both formats locally (Cap'n Proto snapshot + automerge doc).

### Conversation Sync Functions (`chat/record/feed_sync.rs`)

Standalone functions that take `(op, &ctx)` and handle conversation-specific DHT writes:

- **`sync_conv_feed`**: Loads feed data from `local_store`, serializes, and writes head page + feed meta to the member's subkeys in the SMPL record via `with_record`. First-overflow archive allocation now stages the target archive key locally and only publishes `feed_meta.archive_key` after the frozen page + `ArchiveIndex` are durably written; rollover retries reuse any already-published `next_archive_key` instead of minting another orphan DFLT.
- **`sync_conv_manifest`**: Loads manifest from `local_store` and writes to manifest owner subkey.
- **`sync_conv_roster`**: Loads roster from `local_store` and writes to roster owner subkey.
- **`sync_conv_key_ring`**: Loads key ring from `local_store` and writes to key ring owner subkey.

## Dual-Format Storage & Auto-Compaction

### Dual-Format Storage

`CrdtModel` types use a two-column TableDB layout for each model table (`oo_{model_id}`):

| Column | Format | Purpose |
|--------|--------|---------|
| Col 0 | Cap'n Proto packed bytes | **Fast reads** — zero-copy deserialization for UI rendering |
| Col 1 | Automerge document bytes | **CRDT merge** — full change history for conflict-free sync |

**Read path**: `load_local::<T>()` reads Col 0 (Cap'n Proto) first. Snapshot bytes pass through `storage::migration::migrate_and_unpack(...)`; if stale (`version < current`), a background stale-rewrite is queued. If Col 0 is missing, it returns `Default`.

**Write path**: `save_local::<T>()` writes Cap'n Proto snapshot to Col 0. Col 1 (automerge doc) is reconciled on-demand before merge/sync operations.

**Merge path**: `pull_and_merge::<T>()` loads the remote automerge doc from DHT, merges with the local automerge doc via `doc.merge()` (true CRDT semantics — no manual `Mergeable` trait), then saves both columns if the merged state differs from local.

### Auto-Compaction

Automerge documents grow with every edit (they retain full change history). To prevent unbounded growth:

1. After every `save_local`, the automerge doc size is checked against a **16 KB threshold** (`DEFAULT_COMPACTION_THRESHOLD`).
2. If exceeded, a background task runs `snapshots::maybe_compact::<T>()`:
   - **Archives** the current Cap'n Proto snapshot with a millisecond timestamp to the `oo_snapshots` table.
   - **Replaces** the automerge doc (Col 1) with a fresh document containing only current state (no history).
   - **Prunes** old snapshots per the user's retention policy.

Cross-device merge still works after compaction because `reconcile_write` produces the correct current state regardless of history depth.

### Snapshots

Archived snapshots are stored in the `oo_snapshots` TableDB table (2 columns: index + data blobs). Key features:

- **Time-travel**: Users can browse archived snapshots via `list_snapshots::<T>()` and load a specific point-in-time via `load_snapshot::<T>(timestamp)`. Restore merges items back into the current state (additive, never destructive).
- **Manual snapshots**: Users can create on-demand backup points via `create_manual_snapshot::<T>()`.
- **Retention policy** (`RetentionPolicy`): `Days30` (default), `Days90`, or `Forever`. Applied during compaction to prune expired snapshots.
- **Hard cap**: Maximum 100 snapshots per model per user, enforced regardless of retention policy.

## Important Invariants

- **All writes go through `with_record`**: DHT record open/close lifecycle is managed centrally with a 30s timeout.
- **`is_current()` check**: Guards pre-dispatch, success, and failure paths with current `id` + `sequence_number` ownership so replaced ops neither reach handlers nor mutate newer queue state.
- **`ProcessingGuard`**: RAII guard ensures `IS_PROCESSING` resets even on panic.
- **`scheduled_at` field**: Enables future-scheduled retries without busy-waiting. The drain loop sleeps until the next scheduled op.
- **Network gating**: Queue only drains when `is_attached && public_internet_ready`.
- **Dual-format consistency**: `save_local` always writes both Col 0 and Col 1 atomically. `pull_and_merge` updates both columns when remote state differs.

## How to Add a New Sync Operation Type

### For child-record models (preferred — use `CrdtModel`):

1. **Implement `CrdtModel`** for your type (see `storage/store_trait.rs` for the trait definition — requires `ID`, `DISPLAY_NAME`, `OP_TYPE`, `feature_id()`, `pack()`, `unpack()`).
2. **Choose an `OpType`** for `YourType::OP_TYPE` (new variant in `pending_operation.rs`, or a `Model("...")` entry if you use model IDs).
3. **Register a child handler** in `sync/init.rs` (inside `collect_child_handlers()`), mapping that `OpType` to `ctx.identity()?.sync_child_crdt::<YourType>().await`.
4. **Use `mutate::<YourType, _>(&ctx, ...)`** from `sync/mutate.rs` for mutations. It handles lock → load → closure → save → enqueue.
5. **Update docs**: Add your type to the dispatch table above and the child record table in `dht-architecture.md`.

### For non-model ops (identity subkeys, conversation ops, etc.):

1. **Add the `OpType` variant** in `models/pending_operation.rs`.
2. **Implement the handler** — either as a method on `IdentityContext`, a standalone function under `chat/record/`, or a free function in `sync/init.rs`.
3. **Register the handler** in `sync/init.rs` inside `register_all_handlers()`.
4. **Decide on squashing**: Chat-like ops (each instance is unique) should be excluded from squashing. Most other ops should squash, and each new enqueue should keep its own fresh queue identity while dedup points at the latest owner.
5. **Enqueue from your mutation site**: Use `ctx.enqueue(YourOpType, payload)` or `ctx.enqueue_for_target(YourOpType, target_key)` from `UserCtx`, or the `mutate::<T>()` API which handles enqueue automatically.
6. **Update docs**: Add to the dispatch table above and `README.md` if it uses a new subkey.
