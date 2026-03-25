# Clone Avoidance & Memory Copy Reduction Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Eliminate unnecessary `.clone()`, `.to_vec()`, and redundant memory copies across `src/veilid/` and `src/models/` to reduce allocation pressure on hot paths.

**Architecture:** The changes are organized from inner (compression.rs) to outer (callers), since compression is called on every read/write. Each task is independent — no task depends on another — so they can be executed in any order. All tasks are pure refactors with no behavior change.

**Tech Stack:** Rust, bytes::Bytes, zstd, Veilid API

---

### Task 1: compression.rs — Eliminate `.to_vec()` in `compress()` and `decompress()`

**Files:**
- Modify: `src/veilid/compression.rs:218-280`

The `compress()` and `decompress()` functions take `impl Into<Bytes>` but immediately do `data.to_vec()` to move into `spawn_blocking`. Since `Bytes` is `Send + 'static`, it can move directly.

Additionally, `data[VERSION_HEADER_BYTES..].to_vec()` at line 270 copies the entire compressed payload when `data.slice(VERSION_HEADER_BYTES..)` would be zero-copy.

- [ ] **Step 1: Fix `compress()` — move `Bytes` into `spawn_blocking` instead of `.to_vec()`**

Replace lines 227-231 (dictionary branch):
```rust
// Before:
let data_vec = data.to_vec();
let compressed = spawn_blocking(move || {
    let mut compressor = Compressor::with_dictionary(ZSTD_LEVEL, &dict)?;
    compressor.compress(&data_vec).context("compression failed")
})

// After:
let compressed = spawn_blocking(move || {
    let mut compressor = Compressor::with_dictionary(ZSTD_LEVEL, &dict)?;
    compressor.compress(&data).context("compression failed")
})
```

Replace lines 239-240 (plain branch):
```rust
// Before:
let data_vec = data.to_vec();
let compressed = spawn_blocking(move || compress_plain_blocking(&data_vec)).await??;

// After:
let compressed = spawn_blocking(move || compress_plain_blocking(&data)).await??;
```

- [ ] **Step 2: Fix `decompress()` — use `Bytes::slice()` instead of `[..].to_vec()`**

Replace line 258 (short data branch):
```rust
// Before:
let data_vec = data.to_vec();
let decompressed = spawn_blocking(move || { ... &data_vec ... })

// After:
let decompressed = spawn_blocking(move || {
    domain.map_or_else(
        || decompress_plain_blocking(&data),
        |domain_val| decompress_with_version_blocking(&data, domain_val, 1),
    )
})
```

Replace line 270 (normal decompress path):
```rust
// Before:
let compressed = data[VERSION_HEADER_BYTES..].to_vec();

// After:
let compressed = data.slice(VERSION_HEADER_BYTES..);
```

- [ ] **Step 3: Build check**

Run: `cargo check 2>&1 | head -30`
Expected: No errors. The `Bytes` type derefs to `[u8]` so `&data` works as `&[u8]`, and `data.slice()` returns a zero-copy `Bytes`.

- [ ] **Step 4: Commit**

```bash
git add src/veilid/compression.rs
git commit -m "perf: eliminate .to_vec() copies in compress/decompress hot paths"
```

---

### Task 2: dht_store.rs — Remove `.to_vec()` before `compress()` and on `compressed`

**Files:**
- Modify: `src/veilid/dht_store.rs:93-153`

Both `store()` and `store_unencrypted()` call `data.to_vec()` before passing to `compress()`, but `compress()` takes `impl Into<Bytes>` and `&[u8]` converts to `Bytes` via `Bytes::copy_from_slice`. Since the data is `&[u8]`, passing it directly avoids an intermediate `Vec`.

Also, `store_unencrypted` at line 149 calls `compressed.to_vec()` to pass to `set_dht_value` which takes `Vec<u8>`. Since `compressed` is `Bytes`, `.to_vec()` is unavoidable here but we should use `compressed.into()` or `Vec::from(compressed)` for clarity. Actually, `Bytes` doesn't implement `Into<Vec<u8>>` — `.to_vec()` is the correct approach. But we can avoid the `.to_vec()` on the input to `compress()`.

- [ ] **Step 1: Remove `.to_vec()` on `data` before `compress()` calls**

Line 100 (`store`):
```rust
// Before:
let compressed = compression::compress(data.to_vec(), Some(domain)).await?;

// After:
let compressed = compression::compress(data, Some(domain)).await?;
```

Line 147 (`store_unencrypted`):
```rust
// Before:
let compressed = compression::compress(data.to_vec(), Some(CompressionDomain::Structured)).await?;

// After:
let compressed = compression::compress(data, Some(CompressionDomain::Structured)).await?;
```

- [ ] **Step 2: Build check**

Run: `cargo check 2>&1 | head -30`
Expected: No errors. `&[u8]` implements `Into<Bytes>` via `Bytes::copy_from_slice`.

- [ ] **Step 3: Commit**

```bash
git add src/veilid/dht_store.rs
git commit -m "perf: avoid intermediate .to_vec() before compress() in dht_store"
```

---

### Task 3: table_store.rs — Remove `.to_vec()` before `compress()` and on `decompressed`

**Files:**
- Modify: `src/veilid/table_store.rs:67-132`

Same pattern as dht_store: `store()`, `store_dict()` call `value.to_vec()` before `compress()`, and `load_opt()`, `load_dict_opt()` call `decompressed.to_vec()` on the result of `decompress()` which already returns `Bytes`.

For `load_opt` and `load_dict_opt`, the return type is `Result<Option<Vec<u8>>>`. Changing it to `Bytes` would ripple to 13+ callers. Instead, we keep `.to_vec()` on the return but remove the unnecessary `.to_vec()` on input to `compress()`.

- [ ] **Step 1: Remove `.to_vec()` on `value` before `compress()` calls**

Line 74 (`store`):
```rust
// Before:
let compressed = compression::compress(value.to_vec(), Some(CompressionDomain::Structured)).await?;

// After:
let compressed = compression::compress(value, Some(CompressionDomain::Structured)).await?;
```

Line 112 (`store_dict`):
```rust
// Before:
let compressed = compression::compress(value.to_vec(), None).await?;

// After:
let compressed = compression::compress(value, None).await?;
```

- [ ] **Step 2: Build check**

Run: `cargo check 2>&1 | head -30`
Expected: No errors.

- [ ] **Step 3: Commit**

```bash
git add src/veilid/table_store.rs
git commit -m "perf: avoid intermediate .to_vec() before compress() in table_store"
```

---

### Task 4: sync.rs — Change `get_feature_record()` to return `Option<&str>`

**Files:**
- Modify: `src/models/sync.rs:117-127`
- Modify: `src/veilid/dht_sync.rs:213` (caller)

`get_feature_record()` returns `Option<String>`, allocating a new String on every call. Callers only need `&str` to parse into `RecordKey`. Changing to `Option<&str>` eliminates allocation.

- [ ] **Step 1: Change return type to `Option<&str>`**

```rust
// Before:
pub fn get_feature_record(&self, id: FeatureId) -> Option<String> {
    let key = id.as_str();
    if let Some(record_key) = self.features.get(key) {
        return Some(record_key.clone());
    }
    self.pointer_for(id).map(|cp| cp.key.clone())
}

// After:
pub fn get_feature_record(&self, id: FeatureId) -> Option<&str> {
    let key = id.as_str();
    if let Some(record_key) = self.features.get(key) {
        return Some(record_key);
    }
    self.pointer_for(id).map(|cp| cp.key.as_str())
}
```

- [ ] **Step 2: Build check**

Run: `cargo check 2>&1 | head -30`
Expected: No errors. The caller at `dht_sync.rs:213-214` does `RecordKey::from_str(&record_key_str)` which works with `&str` directly (no need for `&String` deref).

- [ ] **Step 3: Commit**

```bash
git add src/models/sync.rs
git commit -m "perf: return &str from get_feature_record to avoid String allocation"
```

---

### Task 5: veilid_core.rs — Replace `(*change).clone()` with `*change`

**Files:**
- Modify: `src/veilid/veilid_core.rs:80`

`VeilidUpdate::ValueChange(change)` destructures a `Box<VeilidValueChange>`. `(*change).clone()` dereferences and clones. Since `change` is owned (`Box`), `*change` moves out of the box — no clone needed.

- [ ] **Step 1: Replace clone with move-out-of-box**

```rust
// Before:
spawn(dht_watcher::handle_dht_change((*change).clone()));

// After:
spawn(dht_watcher::handle_dht_change(*change));
```

- [ ] **Step 2: Build check**

Run: `cargo check 2>&1 | head -30`
Expected: No errors. `*change` moves the `VeilidValueChange` out of the `Box`.

- [ ] **Step 3: Commit**

```bash
git add src/veilid/veilid_core.rs
git commit -m "perf: move VeilidValueChange out of Box instead of cloning"
```

---

### Task 6: veilid_core.rs — Replace `.contains(&key.to_string())` with `.iter().any()`

**Files:**
- Modify: `src/veilid/veilid_core.rs:176-181`

`is_watched_conversation` calls `.contains(&key.to_string())` which allocates a `String` just for comparison. Using `.iter().any(|k| k == key)` avoids the allocation since `String` implements `PartialEq<str>`.

- [ ] **Step 1: Replace `.contains()` with `.iter().any()`**

```rust
// Before:
pub fn is_watched_conversation(key: &str) -> bool {
    crate::WATCHED_CONVERSATIONS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .contains(&key.to_string())
}

// After:
pub fn is_watched_conversation(key: &str) -> bool {
    crate::WATCHED_CONVERSATIONS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .any(|k| k == key)
}
```

- [ ] **Step 2: Build check**

Run: `cargo check 2>&1 | head -30`
Expected: No errors.

- [ ] **Step 3: Commit**

```bash
git add src/veilid/veilid_core.rs
git commit -m "perf: avoid String allocation in is_watched_conversation"
```

---

### Task 7: sync_queue.rs — Replace `String::from_utf8(op.payload.to_vec())` with `std::str::from_utf8`

**Files:**
- Modify: `src/veilid/sync_queue.rs:159-163`

`String::from_utf8(op.payload.to_vec())` does two allocations: `.to_vec()` copies the bytes, then `from_utf8` wraps them in a `String`. Using `std::str::from_utf8(&op.payload)` does zero allocations since `RecordKey::from_str` only needs a `&str`.

- [ ] **Step 1: Replace with zero-allocation UTF-8 validation**

```rust
// Before:
async fn sync_directory(&self, op: &PendingOperation) -> anyhow::Result<()> {
    let identity_key = RecordKey::from_str(
        &String::from_utf8(op.payload.to_vec()).context("Invalid directory payload")?
    ).map_err(|e| anyhow!("Invalid identity key: {e}"))?;
    dht_sync::create_directory_entry(&op.username, &identity_key).await
}

// After:
async fn sync_directory(&self, op: &PendingOperation) -> anyhow::Result<()> {
    let payload_str = std::str::from_utf8(&op.payload).context("Invalid directory payload")?;
    let identity_key = RecordKey::from_str(payload_str)
        .map_err(|e| anyhow!("Invalid identity key: {e}"))?;
    dht_sync::create_directory_entry(&op.username, &identity_key).await
}
```

- [ ] **Step 2: Build check**

Run: `cargo check 2>&1 | head -30`
Expected: No errors.

- [ ] **Step 3: Commit**

```bash
git add src/veilid/sync_queue.rs
git commit -m "perf: use str::from_utf8 instead of String::from_utf8 + to_vec in sync_directory"
```

---

### Task 8: sample_collector.rs — Avoid cloning keys Vec for hashing

**Files:**
- Modify: `src/veilid/sample_collector.rs:60-68`

`from_structured` clones `pattern.keys` just to sort for hashing. Instead, collect references and sort those.

- [ ] **Step 1: Sort references instead of cloning the Vec**

```rust
// Before:
fn from_structured(pattern: &StructuredPattern) -> Self {
    let mut hasher = DefaultHasher::new();
    pattern.template.hash(&mut hasher);
    let mut keys = pattern.keys.clone();
    keys.sort();
    for k in &keys {
        k.hash(&mut hasher);
    }
    Self(hasher.finish())
}

// After:
fn from_structured(pattern: &StructuredPattern) -> Self {
    let mut hasher = DefaultHasher::new();
    pattern.template.hash(&mut hasher);
    let mut keys: Vec<&String> = pattern.keys.iter().collect();
    keys.sort();
    for k in keys {
        k.hash(&mut hasher);
    }
    Self(hasher.finish())
}
```

- [ ] **Step 2: Build check**

Run: `cargo check 2>&1 | head -30`
Expected: No errors.

- [ ] **Step 3: Commit**

```bash
git add src/veilid/sample_collector.rs
git commit -m "perf: sort references instead of cloning keys Vec for hashing"
```

---

### Task 9: recompression_manager.rs — Remove `.to_vec()` chains

**Files:**
- Modify: `src/veilid/recompression_manager.rs:194-217`

`maybe_recompress_raw` calls `data.to_vec()` before `decompress()` and `recompressed.to_vec()` on the Bytes result. `recompress_legacy` builds a `Vec` with `1u64.to_le_bytes().to_vec()` then extends it.

- [ ] **Step 1: Remove `.to_vec()` before `decompress()` and after `compress()`**

```rust
// Before (maybe_recompress_raw):
let decompressed = compression::decompress(data.to_vec(), Some(domain)).await?;
let recompressed = compression::compress(decompressed, Some(domain)).await?;
Ok(Some(recompressed.to_vec()))

// After:
let decompressed = compression::decompress(data, Some(domain)).await?;
let recompressed = compression::compress(decompressed, Some(domain)).await?;
Ok(Some(recompressed.to_vec()))
```

Note: The final `.to_vec()` on `recompressed` is needed because the return type is `Option<Vec<u8>>`, and changing it would ripple to callers that pass the result to `db.store()` which takes `&[u8]`. We keep it.

```rust
// Before (recompress_legacy):
let mut legacy_with_header = 1u64.to_le_bytes().to_vec();
legacy_with_header.extend_from_slice(data);
let decompressed = compression::decompress(legacy_with_header, Some(domain)).await?;
let recompressed = compression::compress(decompressed, Some(domain)).await?;
Ok(recompressed.to_vec())

// After:
let mut legacy_with_header = Vec::with_capacity(VERSION_HEADER_BYTES + data.len());
legacy_with_header.extend_from_slice(&1u64.to_le_bytes());
legacy_with_header.extend_from_slice(data);
let decompressed = compression::decompress(legacy_with_header, Some(domain)).await?;
let recompressed = compression::compress(decompressed, Some(domain)).await?;
Ok(recompressed.to_vec())
```

- [ ] **Step 2: Build check**

Run: `cargo check 2>&1 | head -30`
Expected: No errors.

- [ ] **Step 3: Commit**

```bash
git add src/veilid/recompression_manager.rs
git commit -m "perf: remove unnecessary .to_vec() in recompression paths"
```

---

### Task 10: models/sync.rs — Remove double `.to_string()` in `set_feature_record`

**Files:**
- Modify: `src/models/sync.rs:130-137`

`set_feature_record` calls `record_key.to_string()` twice — once for the HashMap insert and once for `ChildPointer.key`. We can reuse the same String.

- [ ] **Step 1: Allocate the String once and reuse**

```rust
// Before:
pub fn set_feature_record(&mut self, id: FeatureId, record_key: &str, subkey_count: u16) {
    self.features
        .insert(id.as_str().to_string(), record_key.to_string());
    self.set_pointer_for(id, ChildPointer {
        key: record_key.to_string(),
        subkey_count,
    });
}

// After:
pub fn set_feature_record(&mut self, id: FeatureId, record_key: &str, subkey_count: u16) {
    let key_string = record_key.to_string();
    self.features
        .insert(id.as_str().to_string(), key_string.clone());
    self.set_pointer_for(id, ChildPointer {
        key: key_string,
        subkey_count,
    });
}
```

- [ ] **Step 2: Build check**

Run: `cargo check 2>&1 | head -30`
Expected: No errors.

- [ ] **Step 3: Commit**

```bash
git add src/models/sync.rs
git commit -m "perf: reuse String allocation in set_feature_record"
```
