# Concurrency Patterns & Safety

This document describes every concurrency primitive the application uses, why it exists, how to use it correctly, and what mistakes to avoid.

---

## Table of Contents

1. [Session Epoch Guard](#session-epoch-guard)
2. [Per-Key Store Lock](#per-key-store-lock)
3. [Spawn Patterns](#spawn-patterns)
4. [GlobalSignal Safety](#globalsignal-safety)
5. [Static Mutexes](#static-mutexes)
6. [Cross-Platform Time](#cross-platform-time)
7. [Anti-Patterns](#anti-patterns)

---

## Session Epoch Guard

**File:** `src/helpers/session.rs`

### Problem

After logout → login, async tasks from the *previous* session may still be in-flight (DHT pulls, feed merges, identity syncs). If they complete and write to `USER`, `CONVERSATION_META`, or local storage, they corrupt the new session's state.

### Mechanism

A global `AtomicU64` counter using `SeqCst` ordering:

```
SESSION_EPOCH: AtomicU64 = 0
```

| Function | Behavior |
|----------|----------|
| `current_epoch()` | Reads the counter (`SeqCst` load) |
| `advance_epoch()` | Atomically increments, returns the new value |
| `is_current(epoch)` | Returns `true` if `epoch` matches the current counter |

### When the epoch advances

- **Login:** `admit_user()` calls `advance_epoch()` before writing to `USER` (`helpers/crypto/auth.rs:39`)
- **Logout:** `clear_signals()` calls `advance_epoch()` before wiping all global signals (`helpers/crypto/auth.rs:67`)

### Usage pattern

Every long-running async task must capture the epoch at spawn time and check before writing:

```rust
let epoch = session::current_epoch();

// ... async work: DHT pulls, feed merges, etc. ...

if !session::is_current(epoch) {
    return Ok(()); // Session changed — discard results silently
}

// Safe to write to USER, CONVERSATION_META, local storage, etc.
USER.with_mut(|u| { /* ... */ });
```

### Where it's used

- `veilid/dht_watcher/identity_watcher.rs` — guards identity record merges
- `veilid/dht_watcher/chat_watcher.rs` — guards feed/manifest change handlers
- `helpers/chat_hooks.rs` — guards chat store updates and feed watches
- `veilid/core/app_message.rs` — passes epoch into `PeerSignal` dispatch
- `main.rs` — guards app-state hydration on startup

### ⚠ Rules

1. **Always capture before `.await`** — never call `current_epoch()` after the async work is done.
2. **Check before every write** — a single task may have multiple write points; check at each one.
3. **Return silently** — stale tasks are expected, not errors. Use `return Ok(())`, not `bail!`.

---

## Per-Key Store Lock

**File:** `src/helpers/store_lock.rs`

### Problem

Multiple async tasks can race on the same local record:

```
Task A: load(key) → modify → save(key)
Task B: load(key) → modify → save(key)
                                 ↑ overwrites A's changes
```

This is a classic read-modify-write race. It happens when two feed changes arrive for the same conversation, or two identity pulls overlap.

### Mechanism

A `LockRegistry` — a `HashMap<Vec<u8>, Arc<Mutex<()>>>` behind a `tokio::sync::Mutex`. Each unique key gets its own async mutex. The registry mutex is held only long enough to look up or insert the per-key mutex.

```rust
struct LockRegistry {
    inner: Mutex<HashMap<Vec<u8>, Arc<Mutex<()>>>>,
}
```

Stored in a `static OnceLock<LockRegistry>`.

### Usage pattern

```rust
let _guard = lock_store(key_bytes).await;
// -- critical section: load → modify → save --
let mut data = T::load_local(key_bytes).await?;
data.apply_changes(incoming);
data.save_local(key_bytes).await?;
// _guard drops here, releasing the lock
```

### Where it's used

| Call site | Key | Protects |
|-----------|-----|----------|
| `chat_watcher.rs` — `handle_feed_change` | feed key bytes | `MessagePage` load/merge/save |
| `chat_watcher.rs` — `update_conversation_preview_from_feed` | username bytes | `ConversationIndex` update |
| `identity_watcher.rs` — `pull_child` | username bytes | Child record merge into local state |
| `chat_hooks.rs` — message send/receive | username bytes | `ConversationIndex` update |
| `chat.rs` — `add_contact_from_input` | username bytes | Contact list mutation |
| `invite.rs` — `handle_conversation_invite` | username bytes | Conversation index on invite accept |

### ⚠ Rules

1. **Always lock before load** — acquiring the lock after loading defeats the purpose.
2. **Keep the critical section short** — no network I/O (DHT reads) inside the lock. Load from local store only.
3. **Use the right key** — use `feed_key.as_bytes()` for feed-scoped mutations, `username.as_bytes()` for user-scoped mutations. Mixing keys gives no protection.
4. **Never nest locks** — the registry uses `tokio::sync::Mutex`; nesting different keys is safe, but nesting the *same* key deadlocks.

---

## Spawn Patterns

**File:** `src/helpers/async_utils.rs`  
**Re-exported:** `use crate::helpers::{spawn, spawn_blocking}`

### `spawn` — the default

```rust
pub fn spawn<F>(future: F)
where
    F: Future<Output = ()> + 'static,
{
    dioxus::prelude::spawn(future);
}
```

Runs on the Dioxus runtime. Safe to access all `GlobalSignal`s. Works on all platforms including WASM.

**Use for:** everything — DHT operations, signal writes, UI-triggered async work, timer-based polling.

### `spawn_blocking` — CPU-bound only

```rust
pub async fn spawn_blocking<F, R>(f: F) -> Result<R>
where
    F: FnOnce() -> R + Send + 'static,
    R: Send + 'static,
```

On native: delegates to `tokio::task::spawn_blocking`. On WASM: runs inline (WASM is single-threaded).

**Use for:** Argon2 hashing, zstd level-22 compression, dictionary training, complex math.

**Cannot access signals** — clone all data before entering the closure:

```rust
let password = password.clone();
let hash = spawn_blocking(move || argon2_hash(&password)).await?;
```

### Decision matrix

| Need | Tool |
|------|------|
| Async I/O, signal access, DHT calls | `spawn` |
| CPU-bound (>10ms blocking work) | `spawn_blocking` |
| Pure async I/O, no signals, perf-critical | Still prefer `spawn` (see rules) |

---

## GlobalSignal Safety

**Declared in:** `src/main.rs`

### Signal inventory

| Signal | Type | Purpose |
|--------|------|---------|
| `USER` | `GlobalSignal<Option<User>>` | Current authenticated user |
| `PENDING_USER` | `GlobalSignal<Option<User>>` | User awaiting PIN verification |
| `NAV_BAR_ITEMS` | `GlobalSignal<Vec<NavItemData>>` | Reorderable nav bar |
| `LAST_ACTIVE_ROUTE` | `GlobalSignal<String>` | Route restoration across sessions |
| `NETWORK_STATUS` | `GlobalSignal<NetworkStatus>` | Veilid attachment status |
| `CONVERSATION_META` | `GlobalSignal<HashMap<String, ConversationMetaSnapshot>>` | Live conversation metadata |

### Rules

1. **Must run on Dioxus runtime** — only accessible from `crate::helpers::spawn`. Using `tokio::spawn` panics.
2. **Drop read guards before `.await`** — holding a `SignalReadGuard` across an await point can deadlock the reactive system.

```rust
// ✅ Correct: guard scoped and dropped before await
let username = {
    let guard = USER.read();
    guard.as_ref().map(|u| u.username().to_string())
};
some_async_call(&username).await;

// ❌ Wrong: guard held across await
let guard = USER.read();
let username = guard.as_ref().map(|u| u.username());
some_async_call(username).await; // DEADLOCK RISK
```

3. **Use `with_mut` for fire-and-forget writes** — avoids holding a write guard:

```rust
USER.with_mut(|state| *state = Some(user));
```

---

## Static Mutexes

For data accessed from both Dioxus components and background tasks where `GlobalSignal` doesn't fit (e.g., data needed inside `tokio::spawn` on native for Veilid callbacks).

### `WATCHED_CONVERSATIONS`

```rust
static WATCHED_CONVERSATIONS: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));
```

O(1) membership test on every `ValueChange` event. Determines whether an incoming DHT change is for a conversation we care about.

### `ACTIVE_FEED_WATCHES`

```rust
static ACTIVE_FEED_WATCHES: LazyLock<Mutex<HashMap<String, String>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
```

Maps `feed_key → manifest_key`. Populated when a conversation view mounts, drained on unmount. Used to route `ValueChange` events for feed records back to their parent conversation.

### Rules

1. **Use `std::sync::Mutex`** (not `tokio::sync::Mutex`) — these locks are held for nanoseconds (insert/remove/contains). No async work inside.
2. **Poison recovery** — always use `unwrap_or_else(PoisonError::into_inner)`:

```rust
let mut watched = WATCHED_CONVERSATIONS
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner);
watched.insert(key);
```

3. **Scope the guard** — use block expressions to drop the guard immediately:

```rust
{
    let mut watched = WATCHED_CONVERSATIONS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if !watched.insert(key.to_string()) {
        return; // Already watching
    }
}
// Guard dropped — safe to do async work
```

---

## Cross-Platform Time

**File:** `src/helpers/async_utils.rs`

`std::time::Instant` and `SystemTime::now()` **panic on `wasm32-unknown-unknown`**.

### Safe alternatives

| Function | Returns | Implementation |
|----------|---------|----------------|
| `now_epoch_millis()` | `u64` ms since Unix epoch | `js_sys::Date::now()` on WASM, `SystemTime` on native |
| `now_epoch_secs()` | `u64` seconds since epoch | `now_epoch_millis() / 1000` |
| `sleep_ms(ms)` | async sleep | `setTimeout` on WASM, `tokio::time::sleep` on native |
| `timeout(duration, future)` | `Result<T, IoError>` | `Promise.race` on WASM, `tokio::time::timeout` on native |

### Rules

- Use `now_epoch_millis()` / `now_epoch_secs()` for all timestamps.
- Only use `Instant` or `SystemTime::now()` inside `#[cfg(not(target_arch = "wasm32"))]` blocks.
- Use `sleep_ms()` instead of `tokio::time::sleep()` for cross-platform delays.

---

## Anti-Patterns

### ❌ `tokio::spawn` for signal access

```rust
// PANICS: GlobalSignal accessed outside Dioxus runtime
tokio::spawn(async {
    USER.with_mut(|u| *u = Some(user));
});
```

**Fix:** Use `crate::helpers::spawn`.

### ❌ Missing epoch check

```rust
spawn(async {
    let data = pull_from_dht().await; // Takes 2 seconds
    // User logged out during pull — writing corrupts new session
    USER.with_mut(|u| { /* ... */ });
});
```

**Fix:** Capture epoch before async work, check before write.

### ❌ Load-modify-save without store lock

```rust
spawn(async {
    let mut index = ConversationIndex::load_local(key).await?;
    index.add(conv);
    index.save_local(key).await?; // Another task may have saved between load and here
});
```

**Fix:** Wrap in `lock_store(key).await`.

### ❌ Read guard held across await

```rust
let user = USER.read();
let name = user.as_ref().map(|u| u.username());
do_something(name).await; // Guard still held — deadlock risk
```

**Fix:** Clone the data in a scoped block, drop the guard, then await.

### ❌ Network I/O inside store lock

```rust
let _guard = lock_store(key).await;
let remote = fetch_from_dht(key).await; // Holds lock during network round-trip
let mut local = T::load_local(key).await?;
local.merge(remote);
local.save_local(key).await?;
```

**Fix:** Do network I/O *before* acquiring the lock. The lock protects local state only.

### ❌ `Instant::now()` in cross-platform code

```rust
let start = std::time::Instant::now(); // PANICS on WASM
```

**Fix:** Use `now_epoch_millis()` or gate with `#[cfg(not(target_arch = "wasm32"))]`.
