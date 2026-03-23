# Reactive UI + Performance + Upgrade Bubbling Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make the local-first Dioxus app feel instant by removing animations, adding ambient activity indicators, fixing performance bottlenecks, and bubbling upgrade status to users.

**Architecture:** Three parallel workstreams: (1) Snappy UI — remove animations, add 2px activity line, delete sync toast; (2) Performance — fix double compression, TOTP re-renders, DHT caching; (3) Upgrade bubbling — wire recompression and migration to visible status signals.

**Tech Stack:** Dioxus 0.6 signals, GlobalSignal pattern, Tailwind CSS 4, DaisyUI, Veilid DHT, zstd compression

**Spec:** `docs/superpowers/specs/2026-03-24-reactive-ui-performance-upgrade-design.md`

---

## File Structure

### New Files
| File | Responsibility |
|------|---------------|
| `src/helpers/sync/upgrade_status.rs` | `UpgradeStatus` signal, `UpgradeDomain` enum, helper functions |
| `src/components/overlays/activity_line.rs` | `ActivityLine` component, `ActivityType` enum |

### Modified Files
| File | Changes |
|------|---------|
| `src/components/overlays/error_toast.rs` | Remove animation classes |
| `src/components/overlays/network_status_bar.rs` | Fix dead-letter color, add upgrade indicator |
| `src/components/overlays/mod.rs` | Remove sync_toast, add activity_line |
| `src/router/nav_layout.rs` | Remove SyncToast, add ActivityLine |
| `src/helpers/sync/sync_status.rs` | Batch writes, add helper functions |
| `src/helpers/sync/mod.rs` | Export upgrade_status |
| `src/veilid/dict_sync.rs` | Remove double compression, wire upgrade status |
| `src/veilid/dht_watcher.rs` | Remove show_sync_toast calls |
| `src/components/features/totp.rs` | Split signals, fix toast enum |

### Deleted Files
| File | Reason |
|------|--------|
| `src/components/overlays/sync_toast.rs` | Interruptive toast replaced by ambient line |

---

## Phase 1: Snappy UI (Low Risk, High Impact)

### Task 1.1: Remove Animations from ErrorToast

**Files:**
- Modify: `src/components/overlays/error_toast.rs:11`

- [ ] **Step 1: Remove animation classes**
```rust
// Before:
class: "toast toast-top toast-center sm:toast-end z-100 max-w-md p-4 motion-preset-slide-down motion-duration-500",

// After:
class: "toast toast-top toast-center sm:toast-end z-100 max-w-md p-4",
```

- [ ] **Step 2: Build and verify**
Run: `cargo check`
Expected: No errors

- [ ] **Step 3: Commit**
```bash
git add src/components/overlays/error_toast.rs
git commit -m "fix(ui): remove animation from ErrorToast for instant feedback"
```

### Task 1.2: Delete SyncToast and Remove References

**Files:**
- Delete: `src/components/overlays/sync_toast.rs`
- Modify: `src/components/overlays/mod.rs`
- Modify: `src/router/nav_layout.rs:281`
- Modify: `src/veilid/dht_watcher.rs:76,94`

- [ ] **Step 1: Remove show_sync_toast calls from dht_watcher.rs**
```rust
// Line 76: Remove this line
show_sync_toast("Updated from another device");

// Line 94: Remove this line  
show_sync_toast("Updated from another device");
```

- [ ] **Step 2: Remove SyncToast from nav_layout.rs**
```rust
// Remove line ~281:
SyncToast {}
```

- [ ] **Step 2b: Remove SyncToast from imports**
```rust
// Line ~5 — remove SyncToast from imports:
// BEFORE:
use crate::{components::{ErrorToast, NetworkStatusBar, SyncStatusModal, SyncToast}, ...}
// AFTER:
use crate::{components::{ErrorToast, NetworkStatusBar, SyncStatusModal}, ...}
```

- [ ] **Step 3: Remove sync_toast module from overlays/mod.rs**
```rust
// Remove:
mod sync_toast;
pub use sync_toast::*;
```

- [ ] **Step 4: Delete sync_toast.rs**
```bash
rm src/components/overlays/sync_toast.rs
```

- [ ] **Step 5: Build and verify**
Run: `cargo check`
Expected: No errors about sync_toast

- [ ] **Step 6: Commit**
```bash
git add -A
git commit -m "refactor(ui): delete SyncToast — remote changes show in data directly"
```

### Task 1.3: Fix Network Status Bar Dead-Letter Color

**Files:**
- Modify: `src/components/overlays/network_status_bar.rs:49`

- [ ] **Step 1: Change text-primary to text-error**
```rust
// Before:
span { class: "icon-[line-md--alert-circle] text-primary size-4" }

// After:
span { class: "icon-[line-md--alert-circle] text-error size-4" }
```

- [ ] **Step 2: Build and verify**
Run: `cargo check`
Expected: No errors

- [ ] **Step 3: Commit**
```bash
git add src/components/overlays/network_status_bar.rs
git commit -m "fix(ui): use text-error for dead-letter icon in NetworkStatusBar"
```

### Task 1.4: Batch Sync Status Writes

**Files:**
- Modify: `src/helpers/sync/sync_status.rs:19-25`

- [ ] **Step 1: Rewrite refresh_sync_status to batch writes**
```rust
// Before (2 separate .write() calls):
pub async fn refresh_sync_status() {
    if let Ok(pending) = pending_ops::count_pending().await {
        SYNC_STATUS.write().pending_count = pending;
    }
    if let Ok(dead) = pending_ops::count_dead_letter().await {
        SYNC_STATUS.write().dead_letter_count = dead;
    }
}

// After (single batched write):
pub async fn refresh_sync_status() {
    let pending = pending_ops::count_pending().await.unwrap_or(0);
    let dead = pending_ops::count_dead_letter().await.unwrap_or(0);
    let mut status = SYNC_STATUS.write();
    status.pending_count = pending;
    status.dead_letter_count = dead;
}
```

- [ ] **Step 2: Build and verify**
Run: `cargo check`
Expected: No errors

- [ ] **Step 3: Commit**
```bash
git add src/helpers/sync/sync_status.rs
git commit -m "perf: batch SYNC_STATUS writes to reduce re-renders"
```

---

## Phase 2: Activity Line Component

### Task 2.1: Create Upgrade Status Signal

**Files:**
- Create: `src/helpers/sync/upgrade_status.rs`
- Modify: `src/helpers/sync/mod.rs`

- [ ] **Step 1: Create upgrade_status.rs**
```rust
use dioxus::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UpgradeDomain {
    #[default]
    None,
    Chat,
    Structured,
    Schema,
}

impl UpgradeDomain {
    pub fn display_name(self) -> &'static str {
        match self {
            UpgradeDomain::None => "",
            UpgradeDomain::Chat => "Chat data",
            UpgradeDomain::Structured => "App data",
            UpgradeDomain::Schema => "Schema",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct UpgradeStatus {
    pub is_upgrading: bool,
    pub items_total: u64,
    pub items_completed: u64,
    pub domain: UpgradeDomain,
}

pub static UPGRADE_STATUS: GlobalSignal<UpgradeStatus> = Signal::global(UpgradeStatus::default);

pub fn set_upgrade_status(domain: UpgradeDomain, total: u64) {
    let mut status = UPGRADE_STATUS.write();
    status.is_upgrading = true;
    status.domain = domain;
    status.items_total = total;
    status.items_completed = 0;
}

pub fn increment_upgrade_progress(count: u64) {
    UPGRADE_STATUS.write().items_completed += count;
}

pub fn clear_upgrade_status() {
    *UPGRADE_STATUS.write() = UpgradeStatus::default();
}
```

- [ ] **Step 2: Add to mod.rs**
```rust
pub mod upgrade_status;
pub use upgrade_status::*;
```

- [ ] **Step 3: Build and verify**
Run: `cargo check`
Expected: No errors

- [ ] **Step 4: Commit**
```bash
git add src/helpers/sync/upgrade_status.rs src/helpers/sync/mod.rs
git commit -m "feat: add UpgradeStatus signal with UpgradeDomain enum"
```

### Task 2.2: Create Activity Line Component

**Files:**
- Create: `src/components/overlays/activity_line.rs`
- Modify: `src/components/overlays/mod.rs`
- Modify: `src/router/nav_layout.rs`

- [ ] **Step 1: Create activity_line.rs**
```rust
use dioxus::prelude::*;

use crate::helpers::sync::sync_status::SYNC_STATUS;
use crate::helpers::sync::upgrade_status::UPGRADE_STATUS;
use crate::NETWORK_STATUS;
use crate::helpers::network::AttachmentQuality;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActivityType {
    #[default]
    None,
    Sync,
    Upgrade,
    Offline,
}

impl ActivityType {
    pub fn color_class(self) -> &'static str {
        match self {
            ActivityType::None => "bg-transparent",
            ActivityType::Sync => "bg-primary",
            ActivityType::Upgrade => "bg-info",
            ActivityType::Offline => "bg-error",
        }
    }
    
    pub fn is_visible(self) -> bool {
        self != ActivityType::None
    }
}

fn determine_activity() -> ActivityType {
    let syncing = SYNC_STATUS.read().in_progress;
    let upgrading = UPGRADE_STATUS.read().is_upgrading;
    let offline = matches!(NETWORK_STATUS.read().attachment_quality, AttachmentQuality::Unknown);
    
    if offline && SYNC_STATUS.read().pending_count > 0 {
        ActivityType::Offline
    } else if upgrading {
        ActivityType::Upgrade
    } else if syncing {
        ActivityType::Sync
    } else {
        ActivityType::None
    }
}

#[component]
pub fn ActivityLine() -> Element {
    let activity = determine_activity();

    rsx! {
        div {
            class: "fixed top-0 left-0 right-0 h-[2px] z-[999] {activity.color_class()}",
            style: if !activity.is_visible() { "opacity: 0" } else { "opacity: 1" },
        }
    }
}
```

- [ ] **Step 2: Add to overlays/mod.rs**
```rust
mod activity_line;
pub use activity_line::*;
```

- [ ] **Step 3: Add ActivityLine to nav_layout.rs**
```rust
// Around line 279, add:
ActivityLine {}
```

- [ ] **Step 4: Build and verify**
Run: `cargo check`
Expected: No errors

- [ ] **Step 5: Commit**
```bash
git add src/components/overlays/activity_line.rs src/components/overlays/mod.rs src/router/nav_layout.rs
git commit -m "feat(ui): add ActivityLine component with type-safe activity colors"
```

### Task 2.3: Add Upgrade Indicator to Network Status Bar

**Files:**
- Modify: `src/components/overlays/network_status_bar.rs:43-57`

- [ ] **Step 1: Add upgrade indicator in sync_icon logic**
```rust
// Add after the existing sync_icon logic:
let sync_icon = if UPGRADE_STATUS.read().is_upgrading {
    Some(rsx! {
        span { class: "icon-[line-md--loading-twotone-loop] text-info size-4" }
    })
} else if sync.in_progress {
    // ... existing logic
};
```

- [ ] **Step 2: Add import**
```rust
use crate::helpers::sync::upgrade_status::UPGRADE_STATUS;
```

- [ ] **Step 3: Build and verify**
Run: `cargo check`
Expected: No errors

- [ ] **Step 4: Commit**
```bash
git add src/components/overlays/network_status_bar.rs
git commit -m "feat(ui): show upgrade indicator in NetworkStatusBar"
```

---

## Phase 3: Performance P0

### Task 3.1: Fix Double Compression in dict_sync.rs

**Files:**
- Modify: `src/veilid/dict_sync.rs:64-74, 122-128`

**Background:** Dictionary blobs are currently compressed twice — once with plain zstd, then again with Structured dictionary inside `write_subkey`. The fix is to remove the inner compression and let `write_subkey` handle it once. All devices have Structured v1 embedded, so they can decompress dictionary blobs.

- [ ] **Step 1: Remove inner compress calls in publish_to_dht**
```rust
// BEFORE (lines 64-74):
let chat_compressed = compression::compress(chat_dict, None).await?;
let struct_compressed = compression::compress(struct_dict, None).await?;

sync_manager::write_subkey(
    identity_key.clone(),
    Some(keypair.clone()),
    SUBKEY_CHAT_DICT,
    &chat_compressed,
    secret,
    CompressionDomain::Structured,
).await?;
sync_manager::write_subkey(
    identity_key,
    Some(keypair),
    SUBKEY_STRUCT_DICT,
    &struct_compressed,
    secret,
    CompressionDomain::Structured,
).await?;

// AFTER — pass raw bytes:
sync_manager::write_subkey(
    identity_key.clone(),
    Some(keypair.clone()),
    SUBKEY_CHAT_DICT,
    chat_dict,  // raw bytes
    secret,
    CompressionDomain::Structured,
).await?;
sync_manager::write_subkey(
    identity_key,
    Some(keypair),
    SUBKEY_STRUCT_DICT,
    struct_dict,  // raw bytes
    secret,
    CompressionDomain::Structured,
).await?;
```

- [ ] **Step 2: Fix sync_one to not double-decompress**
```rust
// BEFORE (lines 122-128):
let compressed = sync_manager::read_subkey(
    identity_key.clone(),
    subkey,
    secret,
    CompressionDomain::Structured,
).await?;
let dict = compression::decompress(compressed, None).await?;
compression::add_dict_version(domain, version, dict.to_vec()).await?;

// AFTER — read_subkey already returns decompressed data:
let dict = sync_manager::read_subkey(
    identity_key.clone(),
    subkey,
    secret,
    CompressionDomain::Structured,
).await?;
compression::add_dict_version(domain, version, dict).await?;
```

- [ ] **Step 3: Update docstring to match reality**
```rust
// Line 3-5 docstring is misleading. Update to:
//! Dictionary blobs are compressed with Structured dictionary (same as other data).
//! All devices have Structured v1 embedded, so they can decompress.
```

- [ ] **Step 4: Build and verify**
Run: `cargo check`
Expected: No errors

- [ ] **Step 5: Commit**
```bash
git add src/veilid/dict_sync.rs
git commit -m "fix: remove double compression in dict_sync DHT operations"
```

### Task 3.2: Add force_refresh Parameter to DHT Context

**Files:**
- Modify: `src/veilid/dht_context.rs:58-62`

**Background:** `fetch_bytes` hardcodes `force_refresh: true`, forcing network round-trips on every read. Some callers (initial loads, cache reads) don't need fresh data.

- [ ] **Step 1: Add force_refresh parameter**
```rust
// BEFORE:
pub async fn fetch_bytes(&self, subkey: u32, domain: Option<CompressionDomain>) -> Result<Option<bytes::Bytes>> {
    let domain_val = domain.unwrap_or(CompressionDomain::Structured);
    let data = dht_store::load_opt(&self.key, subkey, &self.secret, true, domain_val).await?;
    Ok(data.map(bytes::Bytes::from))
}

// AFTER:
pub async fn fetch_bytes(
    &self,
    subkey: u32,
    domain: Option<CompressionDomain>,
    force_refresh: bool,
) -> Result<Option<bytes::Bytes>> {
    let domain_val = domain.unwrap_or(CompressionDomain::Structured);
    let data = dht_store::load_opt(&self.key, subkey, &self.secret, force_refresh, domain_val).await?;
    Ok(data.map(bytes::Bytes::from))
}
```

- [ ] **Step 2: Update callers to pass appropriate value**
- Sync operations that need fresh data: pass `true`
- Initial loads and routine reads: pass `false`

- [ ] **Step 3: Build and verify**
Run: `cargo check`
Expected: Compilation errors showing all call sites that need updating

- [ ] **Step 4: Fix all call sites**
Update each caller of `fetch_bytes` to pass `true` (preserve current behavior) or `false` (use cache).

- [ ] **Step 5: Build and verify**
Run: `cargo check`
Expected: No errors

- [ ] **Step 6: Commit**
```bash
git add src/veilid/dht_context.rs
git commit -m "perf: add force_refresh parameter to DhtContext::fetch_bytes"
```

### Task 3.3: Split TOTP Signals

**Files:**
- Modify: `src/components/features/totp.rs`

- [ ] **Step 1: Add display_values signal**
```rust
// Add new signal for mutable display values
let display_values: Signal<Vec<(String, u64)>> = use_signal(Vec::new);
```

- [ ] **Step 2: Rename existing signal to token_data**
```rust
// Before:
let tokens: Signal<Vec<(TotpTokenData, String, u64)>> = use_signal(Vec::new);

// After:
let token_data: Signal<Vec<TotpTokenData>> = use_signal(Vec::new);
```

- [ ] **Step 3: Update use_resource to load token_data**
```rust
// Load only TotpTokenData
token_data.set(list.tokens);
display_values.set(list.tokens.iter()
    .map(|t| ("------".to_string(), u64::MAX))
    .collect());
```

- [ ] **Step 4: Update timer loop to only update display_values**
```rust
use_future(move || async move {
    loop {
        let data = token_data.read();
        let updated: Vec<(String, u64)> = data.iter()
            .map(|t| {
                let code = t.calculate_token().unwrap_or_else(|_| "ERR".to_string());
                let remaining = t.seconds_remaining();
                (code, remaining)
            })
            .collect();
        display_values.set(updated);
        sleep_ms(1000).await;
    }
});
```

- [ ] **Step 5: Update render to use both signals**
```rust
for (i, token) in token_data.read().iter().enumerate() {
    let (code, secs) = display_values.read().get(i).cloned().unwrap_or_default();
    // render TokenCard using token for immutable data, code/secs for display
}
```

- [ ] **Step 6: Build and verify**
Run: `cargo check`
Expected: No errors

- [ ] **Step 7: Commit**
```bash
git add src/components/features/totp.rs
git commit -m "perf: split TOTP signals to avoid cloning TotpTokenData every second"
```

---

## Phase 4: Upgrade Bubbling

### Task 4.1: Wire Recompression Manager

**Files:**
- Modify: `src/veilid/recompression_manager.rs`

- [ ] **Step 1: Add import**
```rust
use crate::helpers::sync::upgrade_status::{set_upgrade_status, increment_upgrade_progress, clear_upgrade_status, UpgradeDomain};
```

- [ ] **Step 2: Set status at start of run_recompression_cycle**
```rust
// After checking old_count >= MIN_OLD_ITEMS:
set_upgrade_status(UpgradeDomain::Structured, old_count);
```

- [ ] **Step 3: Increment progress in migrate_table**
```rust
// After each batch is migrated:
increment_upgrade_progress(migrated_count);
```

- [ ] **Step 4: Clear status at end**
```rust
// After all tables migrated:
clear_upgrade_status();
```

- [ ] **Step 5: Build and verify**
Run: `cargo check`
Expected: No errors

- [ ] **Step 6: Commit**
```bash
git add src/veilid/recompression_manager.rs
git commit -m "feat: wire recompression manager to upgrade status"
```

### Task 4.2: Wire Dict Sync

**Files:**
- Modify: `src/veilid/dict_sync.rs`

- [ ] **Step 1: Add import**
```rust
use crate::helpers::sync::upgrade_status::{set_upgrade_status, clear_upgrade_status, UpgradeDomain};
```

- [ ] **Step 2: Set status when pulling new dict version**
```rust
// In check_and_sync, when remote version > local:
set_upgrade_status(UpgradeDomain::Chat, 2); // 2 blobs (chat + structured)
```

- [ ] **Step 3: Clear status after set_current_version**
```rust
clear_upgrade_status();
```

- [ ] **Step 4: Build and verify**
Run: `cargo check`
Expected: No errors

- [ ] **Step 5: Commit**
```bash
git add src/veilid/dict_sync.rs
git commit -m "feat: wire dict sync to upgrade status"
```

---

## Phase 5: P1 Performance Optimizations

### Task 5.1: Fix Unicode Truncation in Chat Preview

**Files:**
- Modify: `src/veilid/dht_watcher.rs:247`

- [ ] **Step 1: Replace chars().take(50) with safe truncation**
```rust
// BEFORE:
entry.last_message_preview = last_msg.content.chars().take(50).collect();

// AFTER:
let truncated: String = last_msg.content
    .char_indices()
    .take_while(|(i, _)| *i < 50)
    .map(|(_, c)| c)
    .collect();
entry.last_message_preview = truncated;
```

- [ ] **Step 2: Build and verify**
Run: `cargo check`
Expected: No errors

- [ ] **Step 3: Commit**
```bash
git add src/veilid/dht_watcher.rs
git commit -m "fix: safe unicode truncation in chat preview"
```

### Task 5.2: Batch Sequence Number in enqueue_profile_and_security

**Files:**
- Modify: `src/veilid/sync_queue.rs:227-236`

- [ ] **Step 1: Read sequence number once**
```rust
// BEFORE:
let seq = pending_ops::next_sequence_number().await?;
pending_ops::enqueue(PendingOperation::new(..., seq)).await?;
let seq = pending_ops::next_sequence_number().await?;  // Second fetch
pending_ops::enqueue(PendingOperation::new(..., seq)).await?;

// AFTER:
let seq = pending_ops::next_sequence_number().await?;
pending_ops::enqueue(PendingOperation::new(..., seq)).await?;
pending_ops::enqueue(PendingOperation::new(..., seq + 1)).await?;
```

- [ ] **Step 2: Build and verify**
Run: `cargo check`
Expected: No errors

- [ ] **Step 3: Commit**
```bash
git add src/veilid/sync_queue.rs
git commit -m "perf: batch sequence number in enqueue_profile_and_security"
```

### Task 5.3: Cache Identity Memo in Conversation View

**Files:**
- Modify: `src/components/features/chat/conversation_view.rs:55-57`

- [ ] **Step 1: Read identity_memo once before loop**
```rust
// BEFORE:
for msg in messages.read().iter() {
    let is_mine = identity_memo()
        .as_ref()
        .is_some_and(|u| u == &msg.sender_username);
    // ...
}

// AFTER:
let my_username = identity_memo().map(|(u, _, _)| u);
for msg in messages.read().iter() {
    let is_mine = my_username.as_ref().is_some_and(|u| u == &msg.sender_username);
    // ...
}
```

- [ ] **Step 2: Build and verify**
Run: `cargo check`
Expected: No errors

- [ ] **Step 3: Commit**
```bash
git add src/components/features/chat/conversation_view.rs
git commit -m "perf: cache identity memo in conversation message loop"
```

---

## Phase 6: Wire Migration Registry (Upgrade Bubbling)

### Task 6.1: Wire Migration Registry to Upgrade Status

**Files:**
- Modify: `src/helpers/migration.rs`

- [ ] **Step 1: Add import**
```rust
use crate::helpers::sync::upgrade_status::{set_upgrade_status, increment_upgrade_progress, clear_upgrade_status, UpgradeDomain};
```

- [ ] **Step 2: Set status in migrate_to_current**
```rust
// When was_migrated is true, set upgrading status
if result.was_migrated {
    set_upgrade_status(UpgradeDomain::Schema, 1);
}
```

- [ ] **Step 3: Clear status after migration**
```rust
// After migration completes
clear_upgrade_status();
```

- [ ] **Step 4: Build and verify**
Run: `cargo check`
Expected: No errors

- [ ] **Step 5: Commit**
```bash
git add src/helpers/migration.rs
git commit -m "feat: wire migration registry to upgrade status"
```

---

## Testing Checklist

After implementation:

- [ ] Run `cargo clippy` — no warnings
- [ ] Run `cargo check` — no errors
- [ ] Manual test: ErrorToast appears instantly (no slide animation)
- [ ] Manual test: Remote DHT change — no toast, data updates in place
- [ ] Manual test: Activity line appears during sync (primary color)
- [ ] Manual test: Activity line appears during upgrade (info color)
- [ ] Manual test: Activity line visible behind Dynamic Island on iOS
- [ ] Manual test: TOTP codes update without flicker

---

## Summary

| Phase | Tasks | Risk | Impact |
|-------|-------|------|--------|
| Phase 1: Snappy UI | 4 tasks | Low | High — instant feel |
| Phase 2: Activity Line | 3 tasks | Low | High — ambient awareness |
| Phase 3: Performance P0 | 3 tasks | Medium | High — CPU/memory savings |
| Phase 4: Upgrade Bubbling | 2 tasks | Low | Medium — visible progress |
| Phase 5: P1 Performance | 3 tasks | Low | Medium — minor optimizations |
| Phase 6: Migration Wire | 1 task | Low | Medium — complete upgrade bubbling |

Total: 16 tasks.
