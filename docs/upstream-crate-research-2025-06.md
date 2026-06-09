# Upstream Crate Research — June 2025

Research into improvements, new APIs, and adoption opportunities in key dependencies.

---

## Summary of Current Pinned Versions

| Crate | Version/Rev | Source |
|-------|-------------|--------|
| Dioxus | `2de87c989` (git HEAD) | `github.com/DioxusLabs/dioxus.git` |
| veilid-core | `0.5.3` @ `537785f3` | `gitlab.com/debanjanbasu/veilid.git` (fork) |
| automerge | `0.10.0` | crates.io |
| autosurgeon | `0.12.0` | crates.io |
| zstd | `0.13.3` (zstd-safe `7.2.4`) | crates.io |
| bytes | `1.11.1` | crates.io |

---

## 1. Dioxus — New Features Available

### 1A. `use_action` hook (HIGH PRIORITY)

**What:** A new hook specifically for user-triggered async mutations (form submissions, button clicks, API calls). Unlike `use_resource` which runs on reactive dep changes, `use_action` only runs when explicitly `.call()`'d.

**Signature:**
```rust
let mut save = use_action(save_to_database);
// save.call(data)  — trigger
// save.pending()   — loading state
// save.value()     — Option<Result<T, E>>
```

**Why adopt:** Our project has many manual patterns for async submit flows (form submissions, pairing, DHT writes) that combine `use_signal` + `spawn` + loading state tracking. `use_action` eliminates this boilerplate and provides built-in pending/error states.

**Replaces:** Manual `let loading = use_signal(|| false)` + `spawn(async { loading.set(true); ... })` patterns.

---

### 1B. `use_set_compare` hook (MEDIUM PRIORITY)

**What:** O(1) reactivity for "is this item the active one" patterns. Instead of O(n) re-renders when a selected index changes, only the old and new selection re-render.

**Signature:**
```rust
let compare = use_set_compare(move || count());
// In child: let active = use_set_compare_equal(i, compare);
```

**Why adopt:** Our conversation list and nav items have "selected item" highlighting. Currently every item re-renders when the active item changes. With `use_set_compare`, only the previous and new active item re-render.

**Impact:** Reduces re-renders from O(n) to O(1) for list selection patterns.

---

### 1C. `dioxus-stores` package (MEDIUM PRIORITY)

**What:** Reactive stores for nested data structures. Lazily creates signals per-field, enabling fine-grained subscriptions without nested signals.

```rust
#[derive(Store, Default)]
struct CounterTree {
    count: i32,
    children: Vec<CounterTree>,
}
// store.count() — only subscribes to count field
// store.children() — only subscribes to children field
```

**Why adopt:** Our `User` struct, `LocalConversation`, and `ConversationMeta` are read as whole units even when components only need one field. Stores would allow field-level subscriptions, reducing reactivity fan-out.

**Caveat:** Requires `#[derive(Store)]` on data types. May conflict with existing `Clone`/`PartialEq` requirements.

---

### 1D. `use_waker` hook (LOW PRIORITY)

**What:** A reactive wrapper over `Shared<Receiver<T>>`. Multiple awaiters can wait on the same value (like a broadcast channel).

**Why adopt:** Could simplify some of our signal-based wake patterns in the sync pipeline where multiple components wait for the same event.

---

### 1E. `use_hook_did_run` (LOW — hook authors only)

**What:** Utility for custom hook authors to detect if the outer hook ran this render. Useful for conditional effects.

---

### 1F. Other Notable Changes in Pinned Rev

- `beforeinput` event support (#5581)
- Selection events (#5570)
- Clipboard paste data exposed (#5611)
- Router: query/hash segments preserved on child routes (#5613)
- `ReadStore from MappedMutSignal` fix (#5607) — relevant to Stores adoption
- Wry bumped to 0.54.4 (#5544)
- Dioxus Native (Blitz) sync to 0.3.0-alpha.4 (#5563)

---

## 2. Veilid — New Features Available

### 2A. `transact_dht_records` — Batch DHT Operations (HIGH PRIORITY)

**What:** A new transaction API that batches multiple DHT read/write operations atomically.

**Signature:**
```rust
let txn = api.transact_dht_records(
    vec![record_key_1, record_key_2, ...],
    Some(TransactDHTRecordsOptions { ... }),
).await?;

// Inside transaction:
txn.set(record_key, subkey, data, writer).await?;
txn.get(record_key, subkey, force_refresh).await?;
txn.inspect(record_key, subkeys, scope).await?;
txn.extend(more_record_keys).await?;  // add records mid-transaction

txn.commit().await?;  // or txn.rollback().await?
```

**Why adopt:** Our sync pipeline currently does serial DHT writes (one per pending op). Batch transactions could:
- Reduce round-trips for multi-subkey writes (identity + state + route blob)
- Ensure atomicity for conversation manifest + roster + key-ring updates
- Potentially improve throughput for the drain loop when multiple ops target the same record

**Impact:** Major performance improvement for the drain loop on initial sync and bulk conversation updates.

---

### 2B. `flush_dht_record` — Explicit Record Flush (MEDIUM PRIORITY)

**What:** Force-flush a DHT record to the TableStore immediately, rather than waiting for the background flush task.

**Signature:**
```rust
routing_context.flush_dht_record(record_key, timeout).await?;
```

**Why adopt:** After critical writes (identity record updates, key rotation, pairing completion), we currently rely on the background flush interval. Explicit flushing ensures data durability before proceeding with dependent operations.

---

### 2C. `DhtRecordReport::newer_online_subkeys()` (MEDIUM PRIORITY)

**What:** Returns a `ValueSubkeyRangeSet` of subkeys where the network has newer data than our local copy.

```rust
let report = ctx.inspect_dht_record(key, subkeys, scope).await?;
let stale = report.newer_online_subkeys();
// Only fetch subkeys that are actually newer
```

**Why adopt:** Instead of fetching all subkeys on reconnect/sync, we can use `inspect` + `newer_online_subkeys()` to selectively fetch only stale subkeys. This directly reduces DHT read traffic.

---

### 2D. `TableDB::estimate_storage_size()` (LOW PRIORITY)

**What:** Estimates on-disk size for a key-value pair without writing it.

**Why adopt:** Could be used to predict pending-ops table growth and trigger cleanup earlier, or to estimate dictionary training data sizes.

---

### 2E. Security: Reject Invalid DHT Schema/Signatures (ALREADY INCLUDED)

The pinned revision includes the security fix for rejecting invalid DHT schema and value signatures on inbound operations. This is already active.

---

### 2F. `generate_member_id` (ASSESSMENT NEEDED)

**What:** Generates a MemberId from a writer PublicKey. Part of the SMPL record management.

```rust
api.generate_member_id(&writer_key)?
```

**Why adopt:** If we're currently computing member IDs manually, this provides the canonical implementation.

---

## 3. Automerge 0.10 — Features Available

### 3A. `save_after(heads)` — Incremental Save (HIGH PRIORITY)

**What:** Save only changes made after a set of known heads, rather than the full document.

```rust
let changes_only = doc.save_after(&last_known_heads);
```

**Why adopt:** Our `reconcile_to_automerge` always calls `.save()` which serializes the entire document. For CRDT fields that accumulate history (conversation manifests, rosters), using `save_after` could reduce serialization size by 80%+ for incremental updates.

**Pattern:** Store the last-saved heads alongside the document, use `save_after` for DHT writes, full `save` only for local snapshots.

---

### 3B. `save_nocompress` (MEDIUM PRIORITY)

**What:** Skips DEFLATE compression in the automerge save format.

```rust
let bytes = doc.save_nocompress();  // equivalent to save_with_options(SaveOptions { deflate: false, .. })
```

**Why adopt:** Since we apply our own ZSTD compression (level 22 with dictionaries) on top, the internal DEFLATE compression is wasted CPU. Disabling it saves one compression pass per save.

**Estimate:** ~10-15% faster automerge serialization, especially for larger documents.

---

### 3C. `save_with_options(SaveOptions)` (MEDIUM PRIORITY)

```rust
pub struct SaveOptions {
    pub deflate: bool,         // default: true — disable since we ZSTD compress
    pub retain_orphans: bool,  // default: true — set to false to drop orphan changes
}
```

**Why adopt:** `retain_orphans: false` can shrink documents that have accumulated detached branches (e.g., from failed merges during offline periods). Combine with `deflate: false` for our use case.

---

### 3D. `diff_incremental()` — Patch Generation (MEDIUM PRIORITY)

**What:** Returns patches (changes) since the last diff cursor update, without re-diffing the entire document.

```rust
let patches = doc.diff_incremental();
// Returns Vec<Patch> of what changed since last call
```

**Why adopt:** Useful for efficiently detecting what fields changed after a remote merge, enabling targeted UI updates rather than re-reading the whole document.

---

### 3E. `load_unverified_heads` — Faster Loading (LOW PRIORITY)

**What:** Loads a document without verifying the change graph integrity. Faster but skips validation.

**Why adopt:** For non-critical reads (displaying cached data, preview loads), this could speed up document loading. Not suitable for writes or sync operations.

---

### 3F. `stats()` — Document Metrics (LOW PRIORITY)

**What:** Returns `Stats { num_ops, num_changes, num_actors, ... }` without full serialization.

**Why adopt:** Monitoring document growth to trigger compaction or warn about bloated CRDT documents. Cheap check before expensive operations.

---

### 3G. `Bundle` API (EXPERIMENTAL — MONITOR)

**What:** Bundle specific changes by hash into a transferable format. Marked as experimental/unstable.

**Why adopt (future):** Could enable cherry-picking specific changes for targeted sync rather than full-document transfer.

---

## 4. zstd 0.13.3 — Optimization Opportunities

### 4A. `WriteBuf` for `[u8]` — Pre-allocated Buffer Compression (HIGH PRIORITY)

**What:** `zstd-safe` implements `WriteBuf` for `[u8]` slices, allowing compression directly into pre-allocated buffers without Vec allocation.

```rust
use zstd_safe::compress_bound;

// Pre-allocate output buffer
let max_size = compress_bound(input.len());
let mut output = vec![0u8; max_size];

// Compress directly into the buffer (no intermediate allocation)
cctx.compress_using_cdict(&mut output[..], input, &cdict)?;
```

**Why adopt:** Our compression codec currently creates new `Vec<u8>` allocations per compress call. Using pre-allocated buffers with `compress_bound` sizing eliminates allocation pressure on the hot path.

**Impact:** Reduces allocations in DHT write pipeline (compress → encrypt → write).

---

### 4B. `CCtx` Reuse with `reset()` (HIGH PRIORITY)

**What:** `CCtx::reset(ResetDirective)` resets the compression context for reuse without reallocation. The zstd documentation explicitly recommends "allocate a single context per thread and re-use it."

**Current state:** Our `codec_blocking.rs` already uses `Compressor` pools (via `PoolKey`). Verify the pool properly calls `reset()` between uses rather than creating new compressors.

**Check:** Ensure `compress_with_pool` reuses the context correctly. If it's creating `Compressor::with_dictionary()` on each call within the pool, that defeats the purpose.

---

### 4C. `compress_using_cdict` — Pre-computed Dictionary (MEDIUM)

**What:** `CDict` is a pre-compiled dictionary that avoids re-parsing the dictionary on every compression call. This is separate from loading a dictionary — it's the compiled/indexed form.

**Why adopt:** If our compressor pool creates `Compressor::with_dictionary(level, dict_bytes)` each time it's checked out, switching to a persistent `CDict` + `compress_using_cdict()` avoids repeated dictionary parsing.

---

### 4D. `compress_bound()` for Buffer Sizing (LOW)

**What:** Returns the maximum compressed size for a given input size.

**Why adopt:** When writing compressed data into fixed DHT subkey slots (32KB limit), we can check `compress_bound(uncompressed_len)` to know if the data might not fit, and warn/split early.

---

## 5. Bytes 1.11.1 — Already Optimal

The project uses `bytes = "1"` with `extra-platforms` feature. Version 1.11.1 is current. No significant new APIs beyond what's already available. The key optimization opportunities with `bytes` are:
- `Bytes::from(vec)` — zero-copy (already used)
- Avoid `Bytes::copy_from_slice` when you have an owned Vec

No action needed.

---

## Priority Summary

### Immediate Wins (Low effort, high impact)

1. **`save_nocompress`** — One-line change: replace `.save()` with `.save_nocompress()` in automerge helpers (we already ZSTD compress)
2. **`CCtx` reuse audit** — Verify pool pattern properly reuses compression contexts
3. **`newer_online_subkeys()`** — Replace "fetch all subkeys" with targeted fetches on reconnect

### Medium-Term Adoption (Design needed)

4. **`transact_dht_records`** — Refactor drain loop to batch writes per-record
5. **`save_after(heads)`** — Track last-saved heads for incremental CRDT serialization
6. **`use_action`** — Replace manual loading/error patterns in form components
7. **Pre-allocated compression buffers** — Use `compress_bound()` + buffer reuse
8. **`flush_dht_record`** — Add explicit flushes after critical writes

### Strategic (Requires architecture discussion)

9. **`dioxus-stores`** — Would require rethinking how User/Conversation state is structured
10. **`use_set_compare`** — Best for conversation list / nav selection patterns
11. **`diff_incremental()`** — Enables targeted UI updates after remote merges
12. **`SaveOptions { retain_orphans: false }`** — Document compaction strategy

---

## Risks / Deprecations

- **`use_on_unmount`** is deprecated in favor of `use_drop` — check if we use it
- **Dioxus v0.7 asset fallback removed** (commit `aefeb8c`) — our pinned rev already includes this
- **Veilid `transact_dht_records`** — Will fail for offline writes (documented constraint)
- **Automerge `Bundle`** — Marked experimental, format may change

---

## Next Steps

1. Audit `src/compression/codec_blocking.rs` pool pattern for proper CCtx reuse
2. Benchmark `save_nocompress()` vs `save()` + our ZSTD pipeline
3. Prototype `transact_dht_records` in the drain loop for multi-subkey writes
4. Add `inspect_dht_record` + `newer_online_subkeys()` to the reconnect/hydration path
5. Replace one form-submit flow with `use_action` as a pilot
