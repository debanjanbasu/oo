# Codebase Pass 2: Bugs, Cleanup & Optimization

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Fix bugs, improve error handling, eliminate dead code, and optimize hot paths discovered in the second full codebase audit.

**Architecture:** Surgical fixes grouped by risk level — bugs first, then error handling, then cleanup/optimization. Each task is independently committable and verifiable via `cargo clippy -- -D warnings`.

**Tech Stack:** Rust, Dioxus, Veilid, zstd, automerge

**Verification:** Every task ends with `cargo clippy -- -D warnings` (must pass clean). No new tests (greenfield phase).

---

## File Map

| File | Changes |
|------|---------|
| `src/veilid/pending_ops.rs` | Fix dedup index leak in `dismiss_from_dead_letter` |
| `src/veilid/dht_store.rs` | Fix compression domain for keypair blob |
| `src/veilid/veilid_core.rs` | Add error logging in `cancel_all_watches` |
| `src/veilid/sync_queue.rs` | Add debug logging for squashed operations |
| `src/models/user/auth.rs` | Add error logging in `logout` |
| `src/models/user/store.rs` | Add error logging in `delete_all_user_data`, extract `pin_key` helper |
| `src/models/chat/message.rs` | Remove unnecessary `.to_string()` allocation |
| `src/components/overlays/activity_bar.rs` | Fix accessibility: div → button |
| `src/components/overlays/mod.rs` | Tighten `show/hide_activity_modal` visibility |

---

### Task 1: Fix dead letter dedup index leak

**Files:**
- Modify: `src/veilid/pending_ops.rs:310-315`

**Bug:** `dismiss_from_dead_letter()` removes from dead letter storage and `dead_letter` BTreeSet, but never cleans the `dedup_by_id` / `dedup` indexes. If a user later enqueues the same `(username, op_type)`, the stale dedup entry may incorrectly squash it.

- [ ] **Step 1: Fix `dismiss_from_dead_letter` to clean dedup indexes**

In `src/veilid/pending_ops.rs`, replace the current function:

```rust
pub async fn dismiss_from_dead_letter(id: u64) -> Result<()> {
    table_store::delete(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_DEAD_LETTER, &id_to_key(id)).await?;
    indexes().write().await.dead_letter.remove(&id);
    refresh_sync_status().await;
    Ok(())
}
```

With:

```rust
pub async fn dismiss_from_dead_letter(id: u64) -> Result<()> {
    table_store::delete(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_DEAD_LETTER, &id_to_key(id)).await?;
    let mut idx = indexes().write().await;
    idx.dead_letter.remove(&id);
    if let Some(dk) = idx.dedup_by_id.remove(&id) {
        if idx.dedup.get(&dk) == Some(&id) {
            idx.dedup.remove(&dk);
        }
    }
    drop(idx);
    refresh_sync_status().await;
    Ok(())
}
```

- [ ] **Step 2: Verify**

Run: `cargo clippy -- -D warnings`
Expected: Clean (6 build-script warnings only)

- [ ] **Step 3: Commit**

```bash
git add src/veilid/pending_ops.rs
git commit -m "fix(sync): clean dedup indexes on dead letter dismiss

Previously dismiss_from_dead_letter removed from storage and dead_letter
BTreeSet but left stale entries in dedup/dedup_by_id. This could cause
future enqueues of the same (username, op_type) to be incorrectly squashed."
```

---

### Task 2: Fix compression domain for keypair blob

**Files:**
- Modify: `src/veilid/dht_store.rs:203-204`

**Bug:** `store_unencrypted()` uses `CompressionDomain::Structured` for the keypair blob (subkey 3), but keypair data is binary, not structured text. The trained dictionary for `Structured` won't help binary data — wasting CPU cycles and potentially producing larger output.

- [ ] **Step 1: Change compression domain to `Plain`**

In `src/veilid/dht_store.rs`, line 204, change:

```rust
let compressed = compression::compress(data.to_vec(), CompressionDomain::Structured).await?;
```

To:

```rust
let compressed = compression::compress(data.to_vec(), CompressionDomain::Plain).await?;
```

- [ ] **Step 2: Verify**

Run: `cargo clippy -- -D warnings`
Expected: Clean

- [ ] **Step 3: Commit**

```bash
git add src/veilid/dht_store.rs
git commit -m "fix(dht): use Plain compression domain for binary keypair blob

store_unencrypted was using CompressionDomain::Structured for the keypair
blob (subkey 3), but keypair data is binary — the trained structured
dictionary cannot help and wastes CPU."
```

---

### Task 3: Add error logging for silent `let _ =` patterns

**Files:**
- Modify: `src/veilid/veilid_core.rs:264-265`
- Modify: `src/models/user/auth.rs:120-124`
- Modify: `src/models/user/store.rs:120-157`

These files silently discard errors from non-critical operations. Per project conventions, secondary operations should log failures with `warn!`.

- [ ] **Step 1: Fix `cancel_all_watches` in veilid_core.rs**

In `src/veilid/veilid_core.rs`, replace lines 264-265:

```rust
let _ = ctx.cancel_dht_watch(record_key.clone(), Some(subkeys.clone())).await;
let _ = ctx.close_dht_record(record_key).await;
```

With:

```rust
if let Err(e) = ctx.cancel_dht_watch(record_key.clone(), Some(subkeys.clone())).await {
    warn!("Failed to cancel DHT watch: {e}");
}
if let Err(e) = ctx.close_dht_record(record_key).await {
    warn!("Failed to close DHT record: {e}");
}
```

Ensure `warn` is imported from `dioxus::logger::tracing`.

- [ ] **Step 2: Fix `logout` in auth.rs**

In `src/models/user/auth.rs`, replace lines 122-123:

```rust
let _ = store::delete_password_hash(username).await;
let _ = store::clear_last_active().await;
```

With:

```rust
if let Err(e) = store::delete_password_hash(username).await {
    warn!("Failed to delete password hash on logout: {e}");
}
if let Err(e) = store::clear_last_active().await {
    warn!("Failed to clear last active on logout: {e}");
}
```

Add `use dioxus::logger::tracing::warn;` if not already imported.

- [ ] **Step 3: Fix `delete_all_user_data` in store.rs**

In `src/models/user/store.rs`, add a local logging helper and replace all `let _ =` calls in `delete_all_user_data` (lines 126-156). Replace the function body with:

```rust
pub async fn delete_all_user_data(username: &str) {
    let key = username.as_bytes();

    let del = |table: &'static str, cols: u32, col: u32, k: &'static [u8]| async move {
        if let Err(e) = table_store::delete(table, cols, col, k).await {
            warn!("delete_all_user_data failed for {table} col {col}: {e}");
        }
    };

    // User table: both columns
    del(USER_TABLE, USER_TABLE_COLS, COL_USER, key).await;
    del(USER_TABLE, USER_TABLE_COLS, COL_PASSWORD_HASH, key).await;

    // Session: last active + PIN attempts
    del(SESSION_TABLE, SESSION_TABLE_COLS, SESSION_COL, LAST_ACTIVE_KEY).await;
    let pin_key: Vec<u8> = [PIN_ATTEMPTS_PREFIX, key].concat();
    if let Err(e) = table_store::delete(SESSION_TABLE, SESSION_TABLE_COLS, SESSION_COL, &pin_key).await {
        warn!("delete_all_user_data failed for session pin_attempts: {e}");
    }

    // Feature tables
    for table in ["oo_app_state", "oo_totp", "oo_chat_contacts", "oo_chat_conv_idx", "oo_chat_messages", "oo_learned_samples", "oo_directory", "oo_dicts"] {
        if let Err(e) = table_store::delete(table, 1, 0, key).await {
            warn!("delete_all_user_data failed for {table}: {e}");
        }
    }
}
```

Note: The closure approach won't work because `key` is `&[u8]` (not `'static`). Use inline `if let Err(e)` for each call, or iterate for the single-column tables. The implementation above handles both cases.

- [ ] **Step 4: Verify**

Run: `cargo clippy -- -D warnings`
Expected: Clean

- [ ] **Step 5: Commit**

```bash
git add src/veilid/veilid_core.rs src/models/user/auth.rs src/models/user/store.rs
git commit -m "fix(logging): replace silent let _ = with warn! for non-critical ops

- veilid_core: log DHT watch cancel / record close failures on logout
- auth: log password hash / last active cleanup failures on logout
- store: log all delete failures in delete_all_user_data"
```

---

### Task 4: Remove unnecessary String allocation in message sync

**Files:**
- Modify: `src/models/chat/message.rs:146`

**Issue:** `String::from_utf8_lossy(conversation_key).to_string()` forces an allocation even when input is valid UTF-8. Since `conversation_key` is always a valid UTF-8 `RecordKey` string, we can avoid the copy.

- [ ] **Step 1: Use `Cow` deref instead of `.to_string()`**

In `src/models/chat/message.rs`, replace line 146:

```rust
let target = String::from_utf8_lossy(conversation_key).to_string();
```

With:

```rust
let target = String::from_utf8_lossy(conversation_key);
```

And line 148, change:

```rust
self.enqueue_with_target(sender, &target).await?;
```

To:

```rust
self.enqueue_with_target(sender, &target).await?;
```

(This should work as-is since `Cow<str>` implements `Deref<Target = str>` and `&Cow<str>` auto-derefs to `&str`.)

- [ ] **Step 2: Verify**

Run: `cargo clippy -- -D warnings`
Expected: Clean

- [ ] **Step 3: Commit**

```bash
git add src/models/chat/message.rs
git commit -m "perf(chat): avoid String allocation in send_and_sync_text

Use Cow<str> deref instead of .to_string() — avoids heap allocation
when conversation_key is already valid UTF-8 (which it always is)."
```

---

### Task 5: Fix accessibility — activity bar clickable div

**Files:**
- Modify: `src/components/overlays/activity_bar.rs:79-94`

**Issue:** The activity status indicator is a clickable `div` without semantic HTML or ARIA role. Screen readers won't recognize it as interactive.

- [ ] **Step 1: Change div to button**

In `src/components/overlays/activity_bar.rs`, replace the outer `div` in the rsx (lines 79-94):

```rust
rsx! {
    button {
        class: "fixed top-[max(0.5rem,env(safe-area-inset-top))] right-2 z-50 flex items-center gap-2 bg-base-100/80 backdrop-blur-sm rounded-full px-3 py-1 shadow-sm cursor-pointer border-none",
        title: tooltip,
        "aria-label": "Show activity status",
        onclick: move |_| show_activity_modal(),

        {network_icon}

        if let Some(icon) = activity_icon {
            {icon}
        }

        // Pending count badge
        if pending_count > 0 {
            span { class: "badge badge-xs badge-primary", "{pending_count}" }
        }
    }
}
```

Key changes: `div` → `button`, added `"aria-label"`, added `border-none` to reset button default border.

- [ ] **Step 2: Verify**

Run: `cargo clippy -- -D warnings`
Expected: Clean

- [ ] **Step 3: Commit**

```bash
git add src/components/overlays/activity_bar.rs
git commit -m "a11y(activity): change clickable div to semantic button

Screen readers now recognize the activity status bar as interactive.
Added aria-label for accessible name."
```

---

### Task 6: Tighten visibility + add sync queue debug logging

**Files:**
- Modify: `src/components/overlays/mod.rs:17,21`
- Modify: `src/veilid/sync_queue.rs:186`

- [ ] **Step 1: Tighten `show/hide_activity_modal` to `pub(super)`**

In `src/components/overlays/mod.rs`, change:

```rust
pub fn show_activity_modal() {
```

To:

```rust
pub(super) fn show_activity_modal() {
```

And:

```rust
pub fn hide_activity_modal() {
```

To:

```rust
pub(super) fn hide_activity_modal() {
```

These are only called within `components/overlays/` submodules.

- [ ] **Step 2: Add debug log for squashed operations**

In `src/veilid/sync_queue.rs`, find the `is_current` check (around line 138):

```rust
if !pending_ops::is_current(op.id, &op.username, op.op_type).await {
    continue;
}
```

Change to:

```rust
if !pending_ops::is_current(op.id, &op.username, op.op_type).await {
    debug!("Skipping squashed op {} ({:?}) for {}", op.id, op.op_type, op.username);
    continue;
}
```

- [ ] **Step 3: Extract `pin_key` helper in store.rs**

In `src/models/user/store.rs`, add a helper function before `load_pin_attempts`:

```rust
fn pin_key(username: &str) -> Vec<u8> {
    [PIN_ATTEMPTS_PREFIX, username.as_bytes()].concat()
}
```

Then update the three PIN functions to use it:

```rust
pub async fn load_pin_attempts(username: &str) -> Result<u32> {
    let Some(bytes) = table_store::load_opt(SESSION_TABLE, SESSION_TABLE_COLS, SESSION_COL, &pin_key(username)).await? else {
        return Ok(0);
    };
    // ... rest unchanged
}

pub async fn store_pin_attempts(username: &str, count: u32) -> Result<()> {
    table_store::store(SESSION_TABLE, SESSION_TABLE_COLS, SESSION_COL, &pin_key(username), &count.to_le_bytes()).await
}

pub async fn clear_pin_attempts(username: &str) -> Result<()> {
    table_store::delete(SESSION_TABLE, SESSION_TABLE_COLS, SESSION_COL, &pin_key(username)).await
}
```

- [ ] **Step 4: Verify**

Run: `cargo clippy -- -D warnings`
Expected: Clean

- [ ] **Step 5: Commit**

```bash
git add src/components/overlays/mod.rs src/veilid/sync_queue.rs src/models/user/store.rs
git commit -m "cleanup: tighten visibility, add debug logging, extract pin_key helper

- Narrow show/hide_activity_modal to pub(super)
- Log squashed sync operations at debug level
- Extract pin_key() helper to DRY up 3 PIN store functions"
```

---

## Deferred (not in this pass)

These were identified but don't warrant immediate action:

| Finding | Reason to defer |
|---------|----------------|
| Merge `merge_by_key` / `merge_by_owned_key` | Working correctly, moderate refactor risk, low ROI |
| Split sample collector mutex | Low contention in practice, premature optimization |
| `DhtContext` → `Arc<DhtContext>` | Built once per drain op, not a hot path |
| Credential change form dedup (PIN/Password) | UI refactor, low bug risk |
| Directory entry bypasses table cache | Single call per user signup, negligible |
| Dead letter auto-retry | Feature request, not a bug |
