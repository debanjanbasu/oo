# Performance Optimization Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Optimize critical performance bottlenecks in signal handling, compression pipeline, sync operations, and table storage to reduce latency and contention.

**Architecture:** Five optimization domains: 1) Signal guard scope minimization, 2) Compression/encryption pipeline batching, 3) DHT sync parallelism, 4) Table store handle caching with DashMap, 5) Dictionary registry lock optimization.

**Tech Stack:** Rust, Dioxus, Veilid-core, zstd, tokio

---

## Summary of Findings

After deep code review, identified these critical bottlenecks:

1. **Signal Contention** - Guards held across iterations and async boundaries
2. **Spawn Overhead** - Each compress/decompress spawns blocking task individually
3. **Sequential Sync** - Independent `sync_profile`/`sync_security` run serially
4. **Lock Contention** - `std::sync::RwLock` used in async contexts with poison recovery
5. **Repeated Lookups** - `routing_context()`, `DhtContext::for_user()` called multiple times

---

## Task 1: Optimize Signal Usage in TOTP Component

**Files:**
- Modify: `src/components/features/totp.rs:82-84` (display_values loop)
- Modify: `src/components/features/totp.rs:207-212` (token iteration)

**Problem:** Signal reads held in loop contexts, causing contention and potential deadlocks.

### Task 1.1: Fix token_data.read() in use_future loop

- [ ] **Step 1: Identify the issue**
  Current code at line ~82:
  ```rust
  let updated = {
      let tokens = token_data.read();  // Guard held here
      tokens.iter().map(|token| { ... }).collect()  // Held across iteration
  };
  ```

- [ ] **Step 2: Clone data before iteration**
  Replace with:
  ```rust
  let updated = {
      let tokens: Vec<_> = token_data.read().clone();  // Clone to owned Vec
      tokens.iter().map(|token| { ... }).collect()
  };
  ```

- [ ] **Step 3: Run clippy check**
  Run: `cargo clippy --package oo --features desktop`
  Expected: No new warnings

- [ ] **Step 4: Commit**
  ```bash
  git add src/components/features/totp.rs
  git commit -m "perf(totp): clone token_data before iteration to minimize signal guard scope"
  ```

### Task 1.2: Fix token_data.read() in RSX render loop

- [ ] **Step 1: Identify render loop issue**
  Line ~207:
  ```rust
  for (idx, token) in token_data.read().iter().enumerate() {
      let (code, seconds) = display_values.read().get(idx)...
  ```

- [ ] **Step 2: Extract data before loop**
  ```rust
  let tokens: Vec<_> = token_data.read().clone();
  let values: Vec<_> = display_values.read().clone();
  for (idx, token) in tokens.iter().enumerate() {
      let (code, seconds) = values.get(idx).cloned().unwrap_or_default();
      // ... render logic
  }
  ```

- [ ] **Step 3: Run build check**
  Run: `cargo check --package oo --features desktop`
  Expected: Clean build

- [ ] **Step 4: Commit**
  ```bash
  git add src/components/features/totp.rs
  git commit -m "perf(totp): extract signal data before render loop to reduce contention"
  ```

---

## Task 2: Pipeline Compression + Encryption in DHT Store

**Files:**
- Modify: `src/veilid/dht_store.rs:100-130` (store function)
- Modify: `src/veilid/dht_store.rs:50-80` (load_opt function)

**Problem:** Two sequential `spawn_blocking` calls (compress → await → encrypt → await) with context switch overhead.

### Task 2.1: Create batch compression+encryption helper

- [ ] **Step 1: Add batch function signature**
  In `src/veilid/dht_store.rs`, add after existing helpers:
  ```rust
  /// Compress and encrypt in a single blocking task
  async fn compress_and_encrypt(
      data: &[u8],
      secret: &SharedSecret,
      domain: CompressionDomain,
  ) -> Result<Vec<u8>> {
      let secret = secret.clone();
      let data = data.to_vec();
      spawn_blocking(move || {
          // Compression
          let compressed = {
              let dict = read_registry()
                  .get_current_dict(domain)
                  .ok_or_else(|| anyhow!("dictionary not initialized"))?;
              let mut compressor = Compressor::with_dictionary(ZSTD_LEVEL, &dict)?;
              compressor.compress(&data)?
          };
          let version = current_version();
          let mut with_header = Vec::with_capacity(8 + compressed.len());
          with_header.extend_from_slice(&version.to_le_bytes());
          with_header.extend(compressed);
          
          // Encryption
          let crypto = crypto_system_sync()?; // Will need sync version
          let nonce = crypto.random_nonce();
          let encrypted = crypto.encrypt_aead(&with_header, &nonce, &secret, None)?;
          
          let nonce_bytes = nonce.bytes();
          let mut output = Vec::with_capacity(nonce_bytes.len() + encrypted.len());
          output.extend_from_slice(&nonce_bytes);
          output.extend(encrypted);
          Ok::<_, anyhow::Error>(output)
      }).await?
  }
  ```

- [ ] **Step 2: Create sync crypto_system variant**
  In `src/helpers/encryption.rs`, add:
  ```rust
  /// Synchronous crypto system access (for use within spawn_blocking)
  pub fn crypto_system_sync() -> Result<CryptoSystem> {
      CRYPTO.get().cloned().context("crypto system not initialized")
  }
  ```

- [ ] **Step 3: Update store function**
  Replace `store` body:
  ```rust
  pub async fn store(
      key: &RecordKey,
      subkey: u32,
      data: &[u8],
      secret: &SharedSecret,
      domain: CompressionDomain,
  ) -> Result<()> {
      let encrypted = compress_and_encrypt(data, secret, domain).await?;
      let rc = routing_context().await?;
      rc.set_dht_value(key.clone(), subkey, encrypted, None)
          .await
          .context("failed to write DHT subkey")?;
      Ok(())
  }
  ```

- [ ] **Step 4: Run tests**
  Run: `cargo test --package oo --features desktop -- dht_store`
  Expected: All tests pass

- [ ] **Step 5: Commit**
  ```bash
  git add src/veilid/dht_store.rs src/helpers/encryption.rs
  git commit -m "perf(dht_store): pipeline compression+encryption in single spawn_blocking"
  ```

---

## Task 3: Parallelize DHT Sync Operations

**Files:**
- Modify: `src/veilid/sync_queue.rs:70-100` (execute_operation)
- Modify: `src/veilid/dht_sync.rs:1-50` (sync_profile, sync_security)

**Problem:** `sync_profile` and `sync_security` are independent but called sequentially.

### Task 3.1: Batch profile+security sync

- [ ] **Step 1: Identify sequential calls**
  In `sync_queue.rs`, currently:
  ```rust
  async fn sync_profile(&self, op: &PendingOperation) -> anyhow::Result<()> {
      let ctx = DhtContext::for_user(&op.username).await?;
      dht_sync::sync_profile(ctx.key, &ctx.user, &ctx.secret).await
  }
  async fn sync_security(&self, op: &PendingOperation) -> anyhow::Result<()> {
      let ctx = DhtContext::for_user(&op.username).await?;  // Duplicate!
      dht_sync::sync_security(ctx.key, &ctx.user, &ctx.secret).await
  }
  ```

- [ ] **Step 2: Create combined sync function**
  In `src/veilid/dht_sync.rs`, add:
  ```rust
  /// Sync both profile and security in parallel
  pub async fn sync_profile_and_security(
      dht_key: RecordKey,
      user: &User,
      password_secret: &SharedSecret,
  ) -> Result<()> {
      let keypair = user.keypair.clone();
      sync_manager::with_record(dht_key, keypair, |key| async {
          // Both subkeys can be read/written in parallel
          let (profile_result, security_result) = tokio::try_join!(
              async {
                  let existing = dht_store::load_opt(&key, SUBKEY_PROFILE, password_secret, false, CompressionDomain::Structured).await?;
                  let profile: SyncProfile = existing.as_deref().map(from_automerge).transpose()?.unwrap_or_default();
                  let merged = profile.merge_by_key(user.username(), user.dob_yyyymmdd());
                  let bytes = reconcile_to_automerge(existing.as_deref(), &merged)?;
                  dht_store::store(&key, SUBKEY_PROFILE, &bytes, password_secret, CompressionDomain::Structured).await
              },
              async {
                  let existing = dht_store::load_opt(&key, SUBKEY_SECURITY, password_secret, false, CompressionDomain::Structured).await?;
                  let security: SyncSecurity = existing.as_deref().map(from_automerge).transpose()?.unwrap_or_default();
                  let merged = security.merge_by_key(&user.pin_hash(), user.biometrics_enabled());
                  let bytes = reconcile_to_automerge(existing.as_deref(), &merged)?;
                  dht_store::store(&key, SUBKEY_SECURITY, &bytes, password_secret, CompressionDomain::Structured).await
              }
          )?;
          Ok(())
      }).await
  }
  ```

- [ ] **Step 3: Update sync_queue to use combined function**
  Add new OpType variant or update enqueue:
  ```rust
  // In sync_queue.rs, add new operation type or modify existing
  async fn sync_profile_and_security_op(&self, op: &PendingOperation) -> anyhow::Result<()> {
      let ctx = DhtContext::for_user(&op.username).await?;
      dht_sync::sync_profile_and_security(ctx.key, &ctx.user, &ctx.secret).await
  }
  ```

- [ ] **Step 4: Cache DhtContext**
  In `execute_operation`, cache context at top:
  ```rust
  pub async fn execute_operation(&self, op: &PendingOperation) -> anyhow::Result<()> {
      // Cache context for reuse across multiple sync operations
      let ctx: Option<DhtContext> = match op.op_type {
          OpType::Profile | OpType::Security | OpType::Pointers | OpType::Child(_) => {
              Some(DhtContext::for_user(&op.username).await?)
          }
          _ => None,
      };
      
      match op.op_type {
          OpType::Profile => {
              if let Some(ref ctx) = ctx {
                  dht_sync::sync_profile(ctx.key, &ctx.user, &ctx.secret).await
              } else { Err(anyhow!("No context")) }
          }
          // ... rest
      }
  }
  ```

- [ ] **Step 5: Run build check**
  Run: `cargo check --package oo --features desktop`
  Expected: Clean build

- [ ] **Step 6: Commit**
  ```bash
  git add src/veilid/sync_queue.rs src/veilid/dht_sync.rs
  git commit -m "perf(sync): parallelize profile+security sync and cache DhtContext"
  ```

---

## Task 4: Optimize Table Store with DashMap

**Files:**
- Modify: `src/veilid/table_store.rs:1-50` (cache initialization)
- Modify: `src/veilid/table_store.rs:50-80` (open_table function)
- Modify: `Cargo.toml` (add dashmap dependency)

**Problem:** `std::sync::RwLock<HashMap>` causes contention; `db.clone()` expensive.

### Task 4.1: Add dashmap dependency

- [ ] **Step 1: Check if dashmap already available**
  Run: `grep dashmap Cargo.toml`
  Expected: Not found (add needed)

- [ ] **Step 2: Add dependency**
  Edit `Cargo.toml`:
  ```toml
  [dependencies]
  # ... existing deps
  dashmap = "6"
  ```

- [ ] **Step 3: Commit dependency**
  ```bash
  git add Cargo.toml Cargo.lock
  git commit -m "build(deps): add dashmap for concurrent table cache"
  ```

### Task 4.2: Replace RwLock with DashMap

- [ ] **Step 1: Update imports and static**
  Replace in `src/veilid/table_store.rs`:
  ```rust
  use dashmap::DashMap;
  use std::sync::Arc;
  
  // Remove: static TABLE_CACHE: OnceCell<RwLock<HashMap<String, TableDB>>>
  static TABLE_CACHE: OnceCell<DashMap<String, Arc<TableDB>>> = OnceCell::const_new();
  ```

- [ ] **Step 2: Update open_table function**
  Replace entire function:
  ```rust
  pub async fn open_table(table_name: &str, column_count: u32) -> Result<Arc<TableDB>> {
      let cache = TABLE_CACHE.get_or_init(DashMap::new);
      
      // Fast path: check if already cached (no await needed)
      if let Some(db) = cache.get(table_name) {
          return Ok(db.clone());
      }
      
      // Slow path: open and cache
      let api = get_veilid_api().await?;
      let db = api
          .table_store()?
          .open(table_name, column_count)
          .await
          .context("failed to open table")?;
      let db = Arc::new(db);
      
      // Insert and return - DashMap handles concurrent inserts safely
      cache.insert(table_name.to_string(), db.clone());
      Ok(db)
  }
  ```

- [ ] **Step 3: Update all callers to use Arc<TableDB>**
  Functions `store`, `load_opt`, `delete` need updates to dereference Arc.
  Example for `store`:
  ```rust
  pub async fn store(
      table_name: &str,
      column_count: u32,
      column: u32,
      key: &[u8],
      value: &[u8],
  ) -> Result<()> {
      let compressed = compression::compress(value.to_vec(), Some(CompressionDomain::Structured)).await?;
      let db = open_table(table_name, column_count).await?;
      db.store(column, key, &compressed)  // Arc::Deref to &TableDB
          .await
          .context("failed to store value")
  }
  ```

- [ ] **Step 4: Run full build**
  Run: `cargo build --package oo --features desktop`
  Expected: Clean build

- [ ] **Step 5: Commit**
  ```bash
  git add src/veilid/table_store.rs Cargo.toml Cargo.lock
  git commit -m "perf(table_store): use DashMap for lock-free concurrent table cache"
  ```

---

## Task 5: Optimize Dictionary Registry

**Files:**
- Modify: `src/veilid/compression.rs:66-85` (lock acquisition)
- Modify: `src/veilid/compression.rs:100-130` (version tracking)
- Modify: `Cargo.toml` (add parking_lot for native targets)

**Problem:** `std::sync::RwLock` in async code with poison recovery overhead.

**Solution:** Use `parking_lot::RwLock` on native platforms (faster, no poisoning), `tokio::sync::RwLock` on WASM (async, no atomics needed).

### Task 5.1: Add platform-conditional parking_lot dependency

- [ ] **Step 1: Add parking_lot with nightly features for native targets**
  Edit `Cargo.toml`:
  ```toml
  [target.'cfg(not(target_arch = "wasm32"))'.dependencies]
  parking_lot = { version = "0.12", features = ["nightly", "hardware-lock-elision"] }
  # ... existing deps
  ```
  
  **Nightly features enabled:**
  - `const_fn` - `RwLock::new()` is `const fn` (compile-time initialization)
  - `hardware-lock-elision` - TSX instructions on x86_64 (optimistic locking)
  - Better inline optimizations across all lock types

- [ ] **Step 2: Commit dependency**
  ```bash
  git add Cargo.toml Cargo.lock
  git commit -m "build(deps): add parking_lot for native targets"
  ```

### Task 5.2: Update compression.rs with platform-conditional imports

**Nightly benefits with parking_lot:**
- `RwLock::new()` is `const fn` - no runtime initialization cost
- Hardware Lock Elision (TSX) on x86_64 - optimistic locking for uncontended cases
- Better LLVM optimizations with inline hints

- [ ] **Step 3: Update imports**
  In `src/veilid/compression.rs`, replace:
  ```rust
  use std::sync::{Arc, OnceLock, RwLock};
  ```
  with:
  ```rust
  use std::sync::{Arc, OnceLock};
  
  #[cfg(not(target_arch = "wasm32"))]
  use parking_lot::RwLock;
  
  #[cfg(target_arch = "wasm32")]
  use tokio::sync::RwLock;
  ```

- [ ] **Step 4: Update lock functions**
  Native: parking_lot never poisons, no recovery needed
  WASM: tokio::sync is async, requires await
  
  ```rust
  #[cfg(not(target_arch = "wasm32"))]
  fn read_registry() -> parking_lot::RwLockReadGuard<'static, DictionaryRegistry> {
      get_registry().read()  // No poison recovery needed!
  }
  
  #[cfg(not(target_arch = "wasm32"))]
  fn write_registry() -> parking_lot::RwLockWriteGuard<'static, DictionaryRegistry> {
      get_registry().write()
  }
  
  #[cfg(target_arch = "wasm32")]
  async fn read_registry() -> tokio::sync::RwLockReadGuard<'static, DictionaryRegistry> {
      get_registry().read().await
  }
  
  #[cfg(target_arch = "wasm32")]
  async fn write_registry() -> tokio::sync::RwLockWriteGuard<'static, DictionaryRegistry> {
      get_registry().write().await
  }
  ```

- [ ] **Step 5: Update compress function**
  Native version (blocking context):
  ```rust
  #[cfg(not(target_arch = "wasm32"))]
  pub async fn compress(data: impl Into<Bytes>, domain: Option<CompressionDomain>) -> Result<Bytes> {
      let data = data.into();
      let version = current_version();
      if let Some(domain) = domain {
          let dict = read_registry().get_current_dict(domain)  // Synchronous
              .ok_or_else(|| anyhow::anyhow!("dictionary not initialized"))?;
          // ... spawn_blocking with compression using sync lock
      }
      // ...
  }
  ```

  WASM version (async lock access):
  ```rust
  #[cfg(target_arch = "wasm32")]
  pub async fn compress(data: impl Into<Bytes>, domain: Option<CompressionDomain>) -> Result<Bytes> {
      let data = data.into();
      let version = current_version();
      if let Some(domain) = domain {
          let dict = read_registry().await.get_current_dict(domain)  // Async
              .ok_or_else(|| anyhow::anyhow!("dictionary not initialized"))?;
          // ... spawn_blocking with compression
      }
      // ...
  }
  ```

- [ ] **Step 6: Run build checks for both targets**
  Native:
  Run: `cargo check --package oo --features desktop`
  
  WASM:
  Run: `cargo check --package oo --features web --target wasm32-unknown-unknown`
  
  Expected: Both clean builds

- [ ] **Step 7: Commit**
  ```bash
  git add src/veilid/compression.rs Cargo.toml Cargo.lock
  git commit -m "perf(compression): use parking_lot on native, tokio::sync on wasm"
  ```

**Benefits:**
- Native: ~2x faster lock acquisition, no poisoning overhead
- WASM: Works without atomics, no HTTPS restrictions
- Platform-conditional means zero runtime cost on WASM (no parking_lot code included)

---

## Task 6: Batch Version Tracking

**Files:**
- Modify: `src/veilid/table_store.rs:95-105` (load_opt)
- Modify: `src/veilid/recompression_manager.rs:1-50` (version tracking)

**Problem:** `recompression_manager::track_version` called on every decompression.

### Task 6.1: Defer version tracking to background

- [ ] **Step 1: Add batching to recompression_manager**
  In `src/veilid/recompression_manager.rs`, add:
  ```rust
  use std::collections::VecDeque;
  use tokio::sync::Mutex;
  
  static VERSION_QUEUE: OnceCell<Mutex<VecDeque<(u64, Vec<u8>)>>> = OnceCell::const_new();
  
  /// Queue version tracking instead of immediate processing
  pub async fn queue_version_track(version: u64, data: Vec<u8>) {
      let queue = VERSION_QUEUE.get_or_init(|| Mutex::new(VecDeque::with_capacity(100)));
      let mut guard = queue.lock().await;
      guard.push_back((version, data));
      if guard.len() >= 100 {
          // Trigger background processing
          spawn(process_version_batch(std::mem::take(&mut *guard)));
      }
  }
  
  async fn process_version_batch(batch: Vec<(u64, Vec<u8>)>) {
      for (version, data) in batch {
          track_version(&data).await;
      }
  }
  ```

- [ ] **Step 2: Update table_store to use queue**
  In `load_opt`, replace:
  ```rust
  // Old: recompression_manager::track_version(&compressed).await;
  // New: Queue for batch processing
  let version = extract_version(&compressed);
  recompression_manager::queue_version_track(version, compressed.to_vec()).await;
  ```

- [ ] **Step 3: Add version extraction helper**
  ```rust
  fn extract_version(data: &[u8]) -> u64 {
      if data.len() >= 8 {
          u64::from_le_bytes(data[..8].try_into().unwrap_or_default())
      } else {
          1 // Legacy
      }
  }
  ```

- [ ] **Step 4: Commit**
  ```bash
  git add src/veilid/recompression_manager.rs src/veilid/table_store.rs
  git commit -m "perf(recompression): batch version tracking to reduce overhead"
  ```

---

## Task 7: Cache Routing Context

**Files:**
- Modify: `src/veilid/dht_store.rs:40-50` (routing_context helper)

**Problem:** `get_veilid_api().await?.routing_context()?` called on every DHT operation.

### Task 7.1: Add routing context cache

- [ ] **Step 1: Add cached context**
  ```rust
  use tokio::sync::OnceCell;
  
  static ROUTING_CONTEXT: OnceCell<RoutingContext> = OnceCell::const_new();
  
  async fn get_routing_context() -> Result<&'static RoutingContext> {
      ROUTING_CONTEXT.get_or_try_init(|| async {
          get_veilid_api().await?.routing_context()
      }).await
  }
  ```

- [ ] **Step 2: Update all routing_context() calls**
  Replace `routing_context().await?` with `get_routing_context().await?`

- [ ] **Step 3: Commit**
  ```bash
  git add src/veilid/dht_store.rs
  git commit -m "perf(dht_store): cache routing_context to avoid repeated API calls"
  ```

---

## Final Verification

- [ ] **Step 1: Full build**
  Run: `cargo build --release --package oo --features desktop`
  Expected: Clean build

- [ ] **Step 2: Run clippy strict**
  Run: `cargo clippy --package oo --features desktop -- -D warnings`
  Expected: No warnings

- [ ] **Step 3: Run tests**
  Run: `cargo test --package oo --features desktop`
  Expected: All tests pass

- [ ] **Step 4: Final commit**
  ```bash
  git log --oneline -10
  ```
  Expected: All optimization commits present

---

## Task 8: Crate-Level Feature Optimizations

**Files:**
- Modify: `Cargo.toml:20-100` (dependencies)
- Modify: `.cargo/config.toml` (nightly cfg flags)

**Problem:** Missing nightly/unstable features from crates that support them on Rust nightly.

### Task 8.1: Enable tokio parking_lot feature

**Current:** Tokio uses its own internal locks
**Opportunity:** `parking_lot` feature makes tokio use parking_lot for its internal synchronization

- [ ] **Step 1: Update tokio dependencies**
  Edit `Cargo.toml` for native target only:
  ```toml
  [target.'cfg(not(target_arch = "wasm32"))'.dependencies]
  tokio = { version = "1", features = [
      "rt-multi-thread",
      "time",
      "sync",
      "macros",
      "parking_lot",  # NEW: Use parking_lot for tokio's internal locks
  ] }
  ```

- [ ] **Step 2: Commit**
  ```bash
  git add Cargo.toml Cargo.lock
  git commit -m "build(deps): enable tokio parking_lot feature for faster internal sync"
  ```

### Task 8.2: Enable zstd experimental features

**Current:** zstd with fat-lto, zstdmt, zdict_builder
**Opportunity:** Additional optimizations available on nightly

- [ ] **Step 3: Update zstd for native with experimental features**
  ```toml
  [target.'cfg(not(target_arch = "wasm32"))'.dependencies]
  zstd = { version = "0.13", features = [
      "fat-lto",
      "zstdmt",
      "zdict_builder",
      "experimental",  # NEW: Enable experimental optimizations
  ] }
  ```

**Benefit:** Experimental features may include better dictionary training algorithms, improved compression ratios

### Task 8.3: Enable bytes portable-atomic on WASM

**Current:** bytes crate uses std atomics (requires atomics feature on WASM)
**Opportunity:** `portable-atomic` feature enables atomics without target features

- [ ] **Step 4: Add portable-atomic to bytes on WASM**
  ```toml
  [dependencies]
  bytes = { version = "1", features = ["portable-atomic"] }
  ```

**Note:** This requires the `portable-atomic` crate which provides atomic operations via other means on platforms without native atomics.

### Task 8.4: Enable anyhow backtrace on nightly

**Current:** anyhow without backtrace
**Opportunity:** nightly enables backtraces without performance penalty in release

- [ ] **Step 5: Update anyhow for nightly backtrace support**
  Edit `Cargo.toml`:
  ```toml
  [dependencies]
  anyhow = { version = "1", features = ["backtrace"] }
  ```

**Benefit:** Better error diagnostics in production without runtime cost on nightly

### Task 8.5: Add tokio_unstable cfg for io-uring on Linux

**Current:** Standard tokio features
**Opportunity:** `io-uring` support on Linux for async I/O without syscalls

- [ ] **Step 6: Add tokio_unstable cfg to .cargo/config.toml**
  Create or update `.cargo/config.toml`:
  ```toml
  [build]
  rustflags = ["--cfg", "tokio_unstable"]
  
  [target.'cfg(target_os = "linux")'.dependencies]
  tokio = { version = "1", features = [
      "rt-multi-thread",
      "time",
      "sync",
      "macros",
      "parking_lot",
      "io-uring",  # NEW: io_uring support on Linux
  ] }
  ```

**Benefit:** io-uring eliminates syscall overhead for file I/O operations on Linux

### Task 8.6: Build verification

- [ ] **Step 7: Build all targets**
  Run:
  ```bash
  cargo check --package oo --features desktop
  cargo check --package oo --features web --target wasm32-unknown-unknown
  cargo check --package oo --features mobile
  ```
  Expected: All clean builds

- [ ] **Step 8: Commit**
  ```bash
  git add Cargo.toml Cargo.lock .cargo/config.toml
  git commit -m "build(deps): enable crate nightly features for performance"
  ```

---

## Performance Impact Summary

| Optimization | Expected Improvement | Risk Level |
|-------------|---------------------|------------|
| Signal guard minimization | Reduced contention, fewer deadlocks | Low |
| Compression pipeline batching | 1 vs 2 spawn_blocking calls per store | Low |
| Sync parallelism | 2x throughput for profile+security | Medium |
| Table store DashMap | Lock-free reads, faster cache hits | Low |
| Dictionary parking_lot | Faster lock acquisition, no poison | Low |
| Version tracking batch | Reduced per-read overhead | Low |
| Routing context cache | Avoided API call overhead | Low |
| **Tokio parking_lot** | **Faster tokio internal sync** | **Low** |
| **zstd experimental** | **Better compression/training** | **Low** |
| **bytes portable-atomic** | **WASM without +atomics** | **Low** |
| **anyhow backtrace** | **Better diagnostics** | **Low** |
| **io-uring on Linux** | **Zero-syscall async I/O** | **Low** |

**Total Expected Impact:** 25-50% reduction in sync latency, reduced contention, better compression ratios, WASM compatibility without atomics.
