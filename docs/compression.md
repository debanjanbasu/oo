# Compression System Architecture

The compression system provides versioned zstd compression with trained dictionaries, optimized for structured records (profiles, settings, config, chat data).

## Key Files

| File | Purpose |
|------|---------|
| `build.rs` | Build-time schema compilation, about metadata generation, and embedded structured dictionary bootstrap with cache/empty-corpus skip warnings |
| `src/compression/codec.rs` | Structured-versioned + plain-raw zstd codec, atomic dictionary snapshots, and per-domain/version context pools |
| `src/compression/trainer.rs` | Background dictionary training (1hr min interval) |
| `src/compression/training_queue/mod.rs` | Training queue facade (patterns + persistence + serialization) |
| `src/compression/training_queue/patterns.rs` | Aggregated pattern CRDT model + training sample conversion |
| `src/compression/training_queue/persistence.rs` | TableDB read/write + stale-rewrite handling |
| `src/compression/training_queue/serialization.rs` | Cap'n Proto pack/unpack helpers for queue payloads |
| `src/compression/samples.rs` | LRU sample collection with auto-flush |
| `src/compression/patterns.rs` | Pattern extraction (n-grams, emojis, templates) |
| `src/compression/recompression.rs` | Migrates old data to current dictionary version |
| `src/veilid/dict_sync.rs` | Cross-device dictionary sync via DHT subkeys 5–7 |
| `src/storage/training_status.rs` | `TRAINING_STATUS` global signal (trainer lifecycle) |
| `src/storage/upgrade_status.rs` | `UPGRADE_STATUS` global signal (recompression progress) |
| `src/components/overlays/activity_bar.rs` | Compact status surface for training/recompression indicators |
| `src/components/overlays/activity_modal.rs` | Detailed background-task status (training + migration progress) |

## Compression Domains

Every piece of data is assigned a `CompressionDomain` that determines which trained dictionary to use:

| Domain | Dictionary | Typical Data |
|--------|------------|-------------|
| `Structured` | Single trained dictionary (from both structured + chat samples) | Profiles, security settings, app state, CRDT metadata, chat messages |
| `Plain` | None — raw zstd | Data where no dictionary improves compression |

There is **one unified dictionary** (`assets/dict/structured.zdict`) trained from both structured field patterns and chat message patterns. `Plain` uses raw zstd at level 22 with no dictionary. `Structured` uses the trained dictionary selected from the `DictionaryRegistry`.

At build time, `build.rs` filters blank/whitespace-only/comment-only text lines and zero-length binary entries before retraining the embedded dictionary. If the filtered corpus is empty, or if the current sample hash still matches the cached dictionary, the build prints a cargo warning and keeps the existing embedded dictionary instead of failing bootstrap.

## Blob Framing

`Structured` and `Plain` now use different on-wire framing:

### Structured blobs

Every structured blob carries an 8-byte little-endian dictionary-version header:

```
┌────────────────────┬──────────────────────────────┐
│ version: u64 (LE)  │ compressed_data: [u8]        │
│ 8 bytes            │ variable length              │
└────────────────────┴──────────────────────────────┘
```

The version identifies which dictionary was used to compress the data. Each structured write takes one atomic `(dict_version, dict_bytes)` snapshot before compression so the header and compressor dictionary cannot disagree during a concurrent dictionary swap.

### Plain blobs

`Plain` blobs are raw zstd frames with **no** version header and **no** dictionary lookup on either the write or read path.

**Constant:** `VERSION_HEADER_BYTES = size_of::<u64>()` (8 bytes, structured only).

## Dictionary Registry

The `DictionaryRegistry` is a global singleton behind an `RwLock` (`parking_lot` on native, `std::sync` on WASM).

```rust
pub struct DictionaryRegistry {
    current_version: u64,
    dicts: HashMap<u64, Arc<[u8]>>,
}
```

**Key behaviors:**

- Holds up to **8 hot dictionary versions** in memory (`MAX_DICT_VERSIONS`). When exceeded, the oldest in-memory version is evicted from the registry/pools, but historical blobs remain persisted in `oo_dicts`.
- On startup, embedded dictionary (`assets/dict/structured.zdict`) loads as **v1**.
- After Veilid is available, `reload_from_tablestore()` eagerly loads the retained recent window from TableDB (`max(1, current - 7)` to `current`); older persisted versions are lazy-loaded on demand before structured decompression.
- Thread-safe reads via `read_registry()`, writes via `write_registry()`.
- Compressor/decompressor contexts are pooled separately by domain + dictionary version (`CODEC_POOLS`) so hot paths reuse zstd contexts without a single global contention lock.

## Compression Flow

```
compress(data, domain)
        │
        ├── domain = Structured
        │       │
        │       ├── read_registry() once → atomic (version, dict) snapshot
        │       ├── acquire pooled Compressor for Structured(version)
        │       ├── compress with snapshot dictionary
        │       └── prepend version header → Bytes
        │
        └── domain = Plain
                │
                ├── acquire pooled plain Compressor
                └── raw zstd frame → Bytes
```

## Decompression Flow

```
decompress(data, domain)
        │
        ├── empty data → return empty Bytes
        │
        ├── domain = Plain
        │       │
        │       ├── use raw payload as-is
        │       └── acquire pooled plain Decompressor
        │
        └── domain = Structured
                │
                ├── require 8-byte version header
                ├── ensure that version is loaded in-memory
                │   (lazy-load from `oo_dicts` if needed)
                └── acquire pooled Decompressor for Structured(version)
                     and decode with the exact-version dictionary
```

**Constant:** `MAX_DECOMPRESSED_BYTES = 10 MB` — safety limit for decompression output.

## Dictionary Training Pipeline

Training is a multi-stage pipeline that runs entirely in the background without blocking the UI.

```
 User data (messages, profile saves)
        │
        ▼
 ┌─────────────────┐
 │ Pattern          │  patterns.rs
 │ Extraction       │  Extract n-grams, emojis, templates.
 │                  │  Privacy-safe: never stores raw content.
 └────────┬────────┘
          ▼
 ┌─────────────────┐
 │ Sample           │  samples.rs
 │ Collector        │  LRU cache (10K entries), dedup via hash.
 │                  │  Auto-flush at 100 pending samples.
 └────────┬────────┘
          │ flush()
          ▼
 ┌─────────────────┐
  │ Training         │  training_queue/mod.rs (+ split modules)
 │ Queue            │  Persists AggregatedPatterns to TableDB.
 │                  │  CRDT merge (autosurgeon) for cross-device sync.
 └────────┬────────┘
          │ TRAIN_NOTIFY
          ▼
 ┌─────────────────┐
 │ Trainer          │  trainer.rs
 │                  │  Wakes on TRAIN_NOTIFY or network status change.
 │                  │  Guards: ≥1000 samples, ≥1hr since last training.
 │                  │  CPU work in spawn_blocking.
 └────────┬────────┘
          │ swap dict
          ▼
 ┌─────────────────┐
 │ Registry         │  codec.rs
 │ Hot-swap         │  Persists to TableDB, updates DictionaryRegistry,
 │                  │  bumps current_version.
 └────────┬────────┘
          │ RECOMPRESS_NOTIFY
          ▼
 ┌─────────────────┐
 │ Recompressor     │  recompression.rs
 │                  │  Migrates old-version data in TableDB.
 └────────┬────────┘
          │ enqueue DictPublish
          ▼
 ┌─────────────────┐
 │ DHT Publish      │  dict_sync.rs
 │                  │  Publishes dict metadata plus
 │                  │  subkeys 6 (current blob)
 │                  │  and 7 (retained bundle).
 └─────────────────┘
```

### Stage 1: Pattern Extraction (`patterns.rs`)

Extracts privacy-safe patterns from raw data:

- **Chat patterns:** Word/n-gram frequencies (1–3 words), emoji frequencies, message type distribution (text, system, stream_chunk), structural templates (e.g., `{sender}:*`).
- **Structured patterns:** Field key templates (values replaced with wildcards, e.g., `username\0*\0dob\0*`), key frequency maps.

Raw content is never stored — only statistical summaries.

### Stage 2: Sample Collection (`samples.rs`)

The `SampleCollector` is a global singleton behind a `Mutex`:

- **LRU cache** with 10,000 entries per domain (`LRU_CAPACITY`), deduplicating by pattern hash (`DefaultHasher`).
- **Auto-flush** at 100 pending samples (`FLUSH_THRESHOLD`): spawns an async task that calls `flush()`.
- **`flush()`** drains the LRU caches, persists patterns to the training queue, clears counters, and notifies `TRAIN_NOTIFY`.

Public API: `collect_chat(pattern)`, `collect_structured(pattern)`.

### Stage 3: Training Queue (`training_queue.rs`)

Persists `AggregatedPatterns` to a TableDB table (`oo_learned_samples`, 3 columns):

| Column | Key | Content |
|--------|-----|---------|
| 0 | `chat` | Chat `AggregatedPatterns` (automerge doc) |
| 1 | `structured` | Structured `AggregatedPatterns` (automerge doc) |
| 2 | `metadata` | Training metadata (last training timestamp) |

`AggregatedPatterns` is a CRDT type (derives `Reconcile` + `Hydrate` via autosurgeon) with fields: `word_freq`, `emoji_freq`, `type_freq`, `templates`, `last_updated`.

`patterns_to_training_samples()` converts aggregated patterns back into synthetic training samples for zstd's dictionary builder.

### Stage 4: Trainer (`trainer.rs`)

A background task spawned via `spawn_trainer()` that loops on three wake sources:

1. `TRAIN_NOTIFY` — set by sample collector on flush.
2. Network status change — via `orchestrator.subscribe()`.
3. Fallback timer — 1 hour (`FALLBACK_INTERVAL_MS`).

**Guards before training:**
- Network must not be `Offline`.
- At least 1,000 total samples (`MIN_TRAINING_SAMPLES`).
- At least 1 hour since last training (`MIN_TRAINING_INTERVAL_SECS`).

**Training (`train_and_swap`):**
1. Load base samples from embedded text file (`assets/dict/samples/structured.txt`) containing the unified structured + chat corpus, ignoring blank/whitespace-only/comment-only lines.
2. Convert learned `AggregatedPatterns` into training samples.
3. Merge base + learned samples. If the merged corpus is empty after filtering, skip training.
4. `spawn_blocking`: call `zstd::dict::from_samples()` with `DICT_SIZE = 16,384` bytes for the unified Structured dictionary.
5. Validate improvement against current dictionaries using fixed test data. Must exceed **1.0%** (`MIN_IMPROVEMENT_PERCENT`).
6. If improved: swap the dictionary for the new version.
7. Enqueue `OpType::DictPublish` for DHT sync.
8. Update `TRAINING_STATUS` (`InProgress` while training, `Idle { last_trained_epoch_ms }` on completion).

### Stage 5: Dictionary Swap (`codec.rs`)

Swaps the trained dictionary to a new version:

1. Persists the dictionary to TableDB under key `structured.v{version}`.
2. Updates the `DictionaryRegistry` in-memory (adds the new hot version, evicting only the oldest in-memory entry if needed).
3. Writes `current_version` to TableDB.
4. Fires `RECOMPRESS_NOTIFY` to wake the recompressor.

All subsequent `compress()` calls immediately use the new dictionary, whether it was trained locally or activated from a synced remote version.

## Recompression (`recompression.rs`)

When dictionaries are swapped, data compressed with old versions should be migrated.

**Tracking:** `track_version()` / `queue_version_track()` now only mark that some old data was observed. Before each recompression cycle, `run_recompression_cycle()` rescans the local structured tables and replaces `OLD_VERSION_COUNT` with the exact remaining old-row count instead of inflating it on repeated reads of the same blob.

**Background task (`spawn_recompressor`):** Wakes on `RECOMPRESS_NOTIFY` or 1-hour fallback. Runs `run_recompression_cycle()`:

1. Rescan wrapper-backed structured tables and compute the exact number of rows still using an older structured dictionary version.
2. Skip if the exact count is below `MIN_OLD_ITEMS` (`50`).
3. Set the upgrade-status UI indicator (`UpgradeDomain`) using that exact row count.
4. Iterate the structured local tables (`oo_learned_samples`, user/session/device storage, CRDT/local-conversation tables, pending-op/invite/archive trackers, snapshot archive, failed-hydration tracker, etc.).
5. For each row: hold the row-level local write lock, re-read the raw row, decompress with the old dict, recompress with the current dict, and store the rewritten bytes back if the row is still unchanged.
6. Recount exact remaining old-version rows and replace `OLD_VERSION_COUNT` with the new value.
7. **Cleanup:** Historical dictionary-blob cleanup is currently deferred. Old dict blobs remain in local `oo_dicts` storage and are lazy-loaded on demand until end-to-end cleanup is proven safe for both local history and remote DHT history.

`UPGRADE_STATUS` is set/advanced/cleared during migration so UI surfaces can show live progress (`total`, `completed`, domain).

## Cross-Device Dictionary Sync (`dict_sync.rs`)

Dictionaries sync across devices via DHT identity record subkeys:

| Subkey | Content | Encryption |
|--------|---------|------------|
| 5 | Dictionary metadata (`dict_version`) | AEAD + zstd (structured dict) |
| 6 | Current trained dictionary blob | AEAD + plain zstd (no dict) |
| 7 | Retained dictionary bundle window | AEAD + plain zstd (no dict) |

Dictionary blobs use `store_encrypted_no_dict()` / `load_opt_no_dict()` to avoid the circular dependency of needing a dictionary to decompress a dictionary.

### Publishing (`publish_to_dht`)

Triggered by `OpType::DictPublish` after training. Batches into a single `with_record` call:

1. Write the current dict blob to subkey 6 first (encrypted, no dict compression).
2. Write the retained recent-version bundle to subkey 7.
3. Read current metadata from subkey 5.
4. Update `dict_version` field, reconcile via automerge.
5. Write updated metadata to subkey 5.

**Ordering rationale:** Blob writes happen before metadata so a remote device that sees the new version in meta can immediately fetch both the current dict and the retained bundle. If meta wrote first, there'd be a window where a watcher sees a version but the blobs are not yet available.

### Syncing (`check_and_sync`)

Called by the DHT watcher when identity record changes. Batches into a single `with_record` call:

1. Read remote metadata from subkey 5.
2. Compare `remote.dict_version` vs `local current_version`, and also check whether the locally retained recent window is missing any versions that the remote bundle should provide.
3. If the remote window is newer or the local retained window is incomplete:
   - Download the retained bundle from subkey 7 and add any missing versions.
   - Fall back to subkey 6 for the current dict if the bundle is absent or does not contain the advertised current version.
   - Activate the remote current version through the same `activate_dict_version()` path used by local swaps so recompression wakes normally.

## How to Add a New Compression Domain

> **In most cases you should NOT add a new domain.** Use `Structured` for text/CRDT data and `Plain` for binary blobs. Only add a domain if you have a genuinely distinct high-volume data type whose patterns differ significantly from existing structured/chat data (e.g., media metadata with unique binary headers).

If you still need a new dictionary-trained domain (e.g., `Media` for media metadata):

1. **Add the variant** to `CompressionDomain` in `codec.rs`:
   ```rust
   pub enum CompressionDomain {
       Structured,
       Media,  // new
       Plain,
   }
   ```

2. **Add `prefix()`** for the new variant (used in TableDB keys):
   ```rust
   Self::Media => "media",
   ```

3. **Add entries to the `dicts` field** in `DictionaryRegistry` for the new domain's versions.

4. **Extend `get_dict()` and `get_current_dict()`** to handle `CompressionDomain::Media`.

5. **Create an embedded base dictionary** at `assets/dict/media.zdict` and load it in `codec::init()`.

6. **Create base training samples** at `assets/dict/samples/media.txt`.

7. **Add pattern extraction** in `patterns.rs` for the new data shape.

8. **Update the trainer** (`trainer.rs`) to train a dictionary for the new domain.

9. **Update the dictionary swap** to include the new domain.

10. **Claim DHT subkeys** for the new domain's current blob / retained-bundle sync in `dict_sync.rs` and update both `publish_to_dht` and `check_and_sync`.

11. **Add the new table** to `recompression.rs` `tables_to_migrate` array if the domain has its own TableDB table.

12. **Update documentation:** Update `README.md` DHT subkey map, `AGENTS.md` key components table, and this file.

## Constants Reference

All tunable constants are centralized in `src/config.rs` (`config::compression` module) unless noted otherwise.

| Constant | Value | Canonical Location | Purpose |
|----------|-------|-------------------|---------|
| `ZSTD_LEVEL` | 22 | `config.rs` | Maximum compression level |
| `VERSION_HEADER_BYTES` | 8 | `codec.rs` | Size of the structured-dictionary version prefix |
| `MAX_DICT_VERSIONS` | 8 | `config.rs` | Max hot dictionary versions kept in memory |
| `MAX_DECOMPRESSED_BYTES` | 10 MB | `config.rs` | Safety limit for decompression output |
| `SAMPLE_LRU_CAPACITY` | 10,000 | `config.rs` | Max entries per domain in sample collector |
| `SAMPLE_FLUSH_THRESHOLD` | 100 | `config.rs` | Pending samples before auto-flush |
| `MIN_TRAINING_SAMPLES` | 1,000 | `config.rs` | Minimum samples before training runs |
| `MIN_TRAINING_INTERVAL_SECS` | 3,600 | `config.rs` | Minimum seconds between training runs |
| `DICT_SIZE` | 16,384 | `config.rs` | Target dictionary size in bytes |
| `MIN_IMPROVEMENT_PERCENT` | 1.0% | `config.rs` | Minimum improvement to swap dictionaries |
| `MIN_OLD_ITEMS_FOR_RECOMPRESSION` | 50 | `config.rs` | Old-version items before recompression triggers |
| `SUBKEY_DICT_META` | 5 | `dict_sync.rs` | DHT subkey for dictionary version metadata |
| `SUBKEY_DICT_BLOB` | 6 | `dict_sync.rs` | DHT subkey for the current dictionary blob |
| `SUBKEY_DICT_BUNDLE` | 7 | `dict_sync.rs` | DHT subkey for the retained dictionary bundle |
