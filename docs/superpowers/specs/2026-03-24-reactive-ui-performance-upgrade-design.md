# Reactive UI + Performance + Upgrade Bubbling Design

**Date:** 2026-03-24  
**Author:** AI Assistant  
**Status:** Draft

## Overview

This design addresses three workstreams for improving the local-first Dioxus app:

1. **Snappy UI** — Remove animations, add ambient status, eliminate interruptive toasts
2. **Performance fixes** — Optimize hot paths identified during code review
3. **Upgrade bubbling** — Make background migrations visible to users

## Design Principles

- **Instant feedback** — In a local-first app where operations complete in <50ms, animations make the UI feel slower. The data *is* the feedback.
- **Ambient awareness** — Status should be always-visible but not interruptive. A thin progress line at the top of the viewport conveys activity without demanding attention.
- **No new modals** — The app already has too many overlays. Don't add more.

---

## Workstream 1: Snappy UI

### 1.1 Remove Animations

| File | Line | Current | Change |
|------|------|---------|--------|
| `src/components/overlays/sync_toast.rs` | 27 | `motion-preset-slide-down motion-duration-500` | Remove both classes |
| `src/components/overlays/error_toast.rs` | 11 | `motion-preset-slide-down motion-duration-500` | Remove both classes |

These 500ms animations delay feedback for operations that complete in milliseconds.

### 1.2 Remove Sync Toast Entirely

The "Updated from another device" toast is noise. The data already changed in place. The user sees the new data immediately.

| File | Lines | Change |
|------|-------|--------|
| `src/components/overlays/sync_toast.rs` | Entire file | Delete |
| `src/veilid/dht_watcher.rs` | 76, 94 | Remove `show_sync_toast("Updated from another device")` calls |
| `src/router/nav_layout.rs` | 281 | Remove `<SyncToast />` component |
| `src/components/overlays/mod.rs` | — | Remove `sync_toast` module and `SYNC_TOAST` signal exports |

Keep `ErrorToast` for actual errors (wrong password, network failure). It appears instantly, no animation.

### 1.3 Add Ambient Activity Line

Create a new component that shows a thin 2px line at the top of the viewport during any background work. The line color reflects the type of activity:

| Activity Type | Color | Tailwind Class |
|---------------|-------|----------------|
| Sync (DHT push/pull) | Primary (brand) | `bg-primary` |
| Upgrade (recompression, migration) | Info (blue) | `bg-info` |
| Both active | Warning (yellow) | `bg-warning` |
| Offline + pending | Error (red) | `bg-error` |

**Dynamic Island Consideration:**

On iOS devices with Dynamic Island (iPhone 14 Pro+), the activity line must be positioned below the island. The existing `CenteredPage` component already uses safe-area insets. The activity line should use the same pattern:

- Use `top: env(safe-area-inset-top)` for the line position
- On devices with Dynamic Island, this places the line below the island
- On devices with a traditional notch, it sits below the notch
- On devices without either, it sits at `top: 0` (or the status bar height)

The line is positioned at the **bottom edge of the safe area** — immediately below the status bar/Dynamic Island, so it's always visible without being obscured.

**New file: `src/components/overlays/activity_line.rs`**

```rust
use dioxus::prelude::*;

use crate::helpers::sync_status::SYNC_STATUS;
use crate::helpers::sync::upgrade_status::UPGRADE_STATUS;
use crate::NETWORK_STATUS;
use crate::helpers::network::AttachmentQuality;

/// Activity type enum for type-safe status tracking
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
    } else if syncing && upgrading {
        // Both active — could use a combined color or prioritize one
        ActivityType::Sync // Default to sync, or create ActivityType::Both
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
            // Position below safe-area-inset-top (Dynamic Island / notch)
            // Uses CSS env() which works on all platforms (returns 0 on desktop)
            class: "fixed left-0 right-0 h-[2px] z-[999] {activity.color_class()}",
            style: r#"
                top: env(safe-area-inset-top, 0px);
                opacity: {if activity.is_visible() { 1 } else { 0 }};
            "#,
        }
    }
}
```

**Alternative: Inside the App Shell**

If `env(safe-area-inset-top)` doesn't work reliably across all platforms (Dioxus web/desktop/mobile), an alternative is to render the line inside the existing app shell where safe-area insets are already handled. The `NavLayout` already has padding for the dock — the activity line can render at the top of the content area:

```rust
// In nav_layout.rs, inside the main content div (before Outlet)
div {
    class: "h-[2px] {activity_color}",
    style: "opacity: {opacity}",
}
Outlet::<Route> {}
```

This approach uses the existing layout's safe-area handling without additional CSS env().

**Wire into `src/router/nav_layout.rs`:**

Add `<ActivityLine />` alongside existing overlays (around line 279).

### 1.4 Fix Status Bar Color

| File | Line | Current | Change |
|------|------|---------|--------|
| `src/components/overlays/network_status_bar.rs` | 49 | `text-primary` | Change to `text-error` |

The dead-letter alert icon should be red, not primary color. This matches `sync_status.rs:85`.

### 1.5 Keep Network Status Bar and Sync Modal

- **`NetworkStatusBar`** — Keep. This is the detailed status view, always visible.
- **`SyncStatusModal`** — Keep. This is the drill-down detail for pending/dead-letter queues.
- **Clicking the pill → opens modal** — This interaction is correct.

### 1.6 Batch Sync Status Writes

| File | Lines | Current | Change |
|------|-------|---------|--------|
| `src/helpers/sync/sync_status.rs` | 19-25 | Two separate `.write()` calls | Batch into single write |

Current code triggers two reactive notifications:

```rust
// Current (triggers 2 re-renders)
if let Ok(pending) = pending_ops::count_pending().await {
    SYNC_STATUS.write().pending_count = pending; // First write
}
if let Ok(dead) = pending_ops::count_dead_letter().await {
    SYNC_STATUS.write().dead_letter_count = dead; // Second write
}
```

Fixed:

```rust
// Fixed (triggers 1 re-render)
let pending = pending_ops::count_pending().await.unwrap_or(0);
let dead = pending_ops::count_dead_letter().await.unwrap_or(0);
let mut status = SYNC_STATUS.write();
status.pending_count = pending;
status.dead_letter_count = dead;
```

---

## Workstream 2: Performance Fixes

### 2.1 P0 — Critical

#### 2.1.1 Double Compression in `dict_sync.rs`

**File:** `src/veilid/dict_sync.rs`  
**Lines:** 64-73

**Problem:** Dictionary blobs are compressed with `compression::compress(dict, None)` (plain zstd), then passed to `write_subkey(... CompressionDomain::Structured)` which compresses again with dictionary-based zstd. This is double compression — wasteful and confusing.

**Current:**

```rust
// Line 64-65: First compression (plain zstd)
let chat_compressed = compression::compress(chat_dict, None).await?;
let struct_compressed = compression::compress(struct_dict, None).await?;

// Line 67-70: Second compression happens inside write_subkey
sync_manager::write_subkey(
    identity_key.clone(),
    Some(keypair.clone()),
    SUBKEY_CHAT_DICT,
    &chat_compressed, // already compressed!
    secret,
    CompressionDomain::Structured, // compresses again
).await?;
```

**Fix:**

Pass raw dictionary bytes directly. Remove the inner `compress` call:

```rust
// Pass raw bytes — write_subkey handles all compression
sync_manager::write_subkey(
    identity_key.clone(),
    Some(keypair.clone()),
    SUBKEY_CHAT_DICT,
    chat_dict, // raw bytes
    secret,
    CompressionDomain::Structured,
).await?;
```

**Read path adjustment:** Remove the inner `decompress` call at line 126 since `load_opt` already returns decompressed data.

#### 2.1.2 TOTP Re-render Every Second

**File:** `src/components/features/totp.rs`  
**Lines:** 62-76, 176

**Problem:** The timer loop clones the entire `Vec<(TotpTokenData, String, u64)>` every second. `TotpTokenData` contains secret bytes and is relatively expensive to clone.

**Current clone sites:**
- Line 56: `tokens.set(list.tokens.iter().map(|t| (t.clone(), ...))`
- Line 64: `tokens.peek().iter().map(|(t, _, _)| t.clone())`
- Line 73: `tokens.set(updated)`
- Line 85: `tokens.read().clone()`
- Line 98-101: `.cloned().collect()`
- Line 176: `tokens.read().clone()`

**Fix: Split into two signals**

```rust
// Immutable token data (loaded once, rarely changes)
let token_data: Signal<Vec<TotpTokenData>> = use_signal(Vec::new);

// Mutable display values (updated by timer)
let display_values: Signal<Vec<(String, u64)>> = use_signal(Vec::new);

// Timer only touches display_values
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

// Render without cloning TotpTokenData
for (i, token) in token_data.read().iter().enumerate() {
    let (code, secs) = display_values.read().get(i).cloned().unwrap_or_default();
    // render token card
}
```

This eliminates 4 of 6 clone sites and avoids cloning `TotpTokenData` every second.

#### 2.1.3 `force_refresh: true` on All DHT Reads

**File:** `src/veilid/dht_context.rs`  
**Line:** 60

**Problem:** `fetch_bytes` hardcodes `force_refresh: true`, forcing a network round-trip on every read. This bypasses Veilid's local cache.

**Current:**

```rust
pub async fn fetch_bytes(&self, subkey: u32, domain: Option<CompressionDomain>) -> Result<Option<bytes::Bytes>> {
    let domain_val = domain.unwrap_or(CompressionDomain::Structured);
    let data = dht_store::load_opt(&self.key, subkey, &self.secret, true, domain_val).await?; // ALWAYS true
    Ok(data.map(bytes::Bytes::from))
}
```

**Fix:** Add a parameter

```rust
pub async fn fetch_bytes(
    &self,
    subkey: u32,
    domain: Option<CompressionDomain>,
    force_refresh: bool, // NEW parameter
) -> Result<Option<bytes::Bytes>> {
    let domain_val = domain.unwrap_or(CompressionDomain::Structured);
    let data = dht_store::load_opt(&self.key, subkey, &self.secret, force_refresh, domain_val).await?;
    Ok(data.map(bytes::Bytes::from))
}
```

**Callers:**
- Sync operations that need fresh data for CRDT merging: pass `true`
- Initial loads and routine reads: pass `false`

### 2.2 P1 — Important

#### 2.2.1 DHT Context Caching in Chat Hooks

**File:** `src/helpers/chat_hooks.rs`  
**Lines:** 51, 109, 139

**Problem:** `dht_secret_for_username` is called 3 times in the same component lifecycle (load, send, typing).

**Fix:** Cache the full DHT context via `use_memo`

```rust
let dht_ctx: Memo<Option<(RecordKey, KeyPair, SharedSecret)>> = use_memo(move || {
    let identity = identity_memo()?;
    let (username, keypair, dht_key_str) = identity;
    let kp = keypair?;
    let dht_key = RecordKey::from_str(&dht_key_str).ok()?;
    let secret = user::dht_secret_for_username(&username).await?;
    Some((dht_key, kp, secret))
});
```

All three call sites use `dht_ctx()` instead of recomputing.

#### 2.2.2 Sample Collector Drain

**File:** `src/veilid/sample_collector.rs`  
**Lines:** 131-137

**Problem:** `drain_chat()` and `drain_structured()` use `iter().cloned().collect()` then `clear()`, doubling memory.

**Fix:** Use `std::mem::take` to swap the cache:

```rust
fn drain_chat(&mut self) -> Vec<ChatPattern> {
    std::mem::take(&mut self.chat_cache).into_values().collect()
}
```

#### 2.2.3 Double Cap'n Proto Serialization

**File:** `src/helpers/sync/store_trait.rs`  
**Lines:** 94-130

**Problem:** `save_local_then_sync` serializes twice (once for local storage, once for enqueue).

**Fix:** Add `save_local_bytes(bytes)` variant that accepts pre-serialized bytes.

#### 2.2.4 Identity Memo Per Message

**File:** `src/components/features/chat/conversation_view.rs`  
**Line:** 55-57

**Problem:** `identity_memo()` called inside the message loop.

**Fix:** Read once before the loop:

```rust
let my_username = identity_memo().map(|(u, _, _)| u);
for msg in messages.read().iter() {
    let is_mine = my_username.as_ref().is_some_and(|u| u == &msg.sender_username);
    // ...
}
```

#### 2.2.5 TOTP Success/Error Same Signal

**File:** `src/components/features/totp.rs`  
**Line:** 33

**Problem:** `error_message` is reused for both errors and success ("Token added successfully!"). The auto-dismiss at line 153-157 can clear real errors.

**Fix:** Use a type-safe enum instead of `Option<String>`:

```rust
#[derive(Debug, Clone, Default)]
pub enum ToastState {
    #[default]
    None,
    Error(ToastKind),
    Success,
}

#[derive(Debug, Clone)]
pub enum ToastKind {
    InvalidUri,
    DuplicateToken,
    NetworkError,
}

// In component:
let toast_state: Signal<ToastState> = use_signal(ToastState::default);

// Render:
match toast_state.read().clone() {
    ToastState::None => rsx! {},
    ToastState::Error(kind) => rsx! {
        div { class: "text-error", "{kind.display_text()}" }
    },
    ToastState::Success => rsx! {
        div { class: "text-success", "Token added successfully!" }
    },
}
```

Auto-dismiss only clears `Success` state, not errors.

#### 2.2.6 Double Sequence Number Fetch

**File:** `src/veilid/sync_queue.rs`  
**Lines:** 227-236

**Problem:** `enqueue_profile_and_security` calls `next_sequence_number()` twice.

**Fix:** Read once, use `seq` and `seq + 1`.

#### 2.2.7 Typing Indicator Per-Keystroke

**File:** `src/components/features/chat/conversation_view.rs`  
**Line:** 120

**Problem:** `send_typing` fires on every `oninput` keystroke.

**Fix:** Debounce — send at most once per 2 seconds.

#### 2.2.8 Login Credential Check Per-Keystroke

**File:** `src/components/auth/login_signup.rs`  
**Lines:** 45-76

**Problem:** `use_effect` fires on every valid keystroke.

**Fix:** Add `sleep_ms(300)` debounce before credential check.

#### 2.2.9 Unicode Truncation in Chat Preview

**File:** `src/veilid/dht_watcher.rs`  
**Line:** 247

**Problem:** `chars().take(50).collect()` can split multi-byte characters.

**Fix:** Use `char_indices` for safe truncation:

```rust
let truncated: String = last_msg.content
    .char_indices()
    .take_while(|(i, _)| *i < 50)
    .map(|(_, c)| c)
    .collect();
```

---

## Workstream 3: Upgrade Status Bubbling

### 3.1 Architecture

Follow the exact same pattern as `SYNC_STATUS`. No new toasts, no new modals.

### 3.2 New Signal

**New file: `src/helpers/sync/upgrade_status.rs`**

Use an enum for the domain instead of `String`. This is type-safe and avoids heap allocations:

```rust
use dioxus::prelude::*;

/// The domain being upgraded — used for type-safe status tracking
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UpgradeDomain {
    #[default]
    None,
    Chat,       // Chat dictionary compression
    Structured, // Structured data dictionary
    Schema,     // Cap'n Proto schema migration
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

/// Helper to set upgrade status
pub fn set_upgrade_status(domain: UpgradeDomain, total: u64) {
    let mut status = UPGRADE_STATUS.write();
    status.is_upgrading = true;
    status.domain = domain;
    status.items_total = total;
    status.items_completed = 0;
}

/// Helper to increment progress
pub fn increment_upgrade_progress(count: u64) {
    UPGRADE_STATUS.write().items_completed += count;
}

/// Helper to clear upgrade status
pub fn clear_upgrade_status() {
    *UPGRADE_STATUS.write() = UpgradeStatus::default();
}
```

### 3.3 Wire Recompression Manager

**File:** `src/veilid/recompression_manager.rs`

| Function | Line | Change |
|----------|------|--------|
| `run_recompression_cycle` | 77 | Set `is_upgrading = true`, `items_total = old_count` |
| `migrate_table` | 128 | Increment `items_completed` after each batch |
| After completion | — | Reset to default |

### 3.4 Wire Migration Registry

**File:** `src/helpers/migration.rs`

| Function | Line | Change |
|----------|------|--------|
| `migrate_to_current` | 78 | Set `is_upgrading = true` when `was_migrated` |
| `migrate_from_version` | 104 | Increment `items_completed` per step |
| After completion | — | Reset to default |

### 3.5 Wire Dict Sync

**File:** `src/veilid/dict_sync.rs`

| Function | Line | Change |
|----------|------|--------|
| `check_and_sync` | 37 | Set `is_upgrading = true` when pulling new dict version |
| After `set_current_version` | — | Reset to default |

### 3.6 Display

The `ActivityLine` component (section 1.3) reads `UPGRADE_STATUS` in addition to `SYNC_STATUS`. No new toast, no new modal. The 2px line at the top of the viewport glows during any background work.

**Optional:** Add upgrade indicator to `NetworkStatusBar`:

```rust
// In network_status_bar.rs sync_icon logic
} else if UPGRADE_STATUS.read().is_upgrading {
    Some(rsx! {
        span { class: "icon-[line-md--loading-twotone-loop] text-info size-4" }
    })
}
```

---

## Files Changed Summary

### Modified Files

| File | Changes |
|------|---------|
| `src/components/overlays/sync_toast.rs` | Remove animations, then delete entire file |
| `src/components/overlays/error_toast.rs` | Remove animations |
| `src/components/overlays/network_status_bar.rs` | Fix dead-letter icon color, add upgrade indicator |
| `src/components/overlays/mod.rs` | Remove sync_toast module |
| `src/router/nav_layout.rs` | Remove SyncToast, add ActivityLine |
| `src/veilid/dht_watcher.rs` | Remove show_sync_toast calls, fix unicode truncation |
| `src/helpers/sync/sync_status.rs` | Batch writes into single operation |
| `src/veilid/dict_sync.rs` | Remove double compression, wire upgrade status |
| `src/components/features/totp.rs` | Split signals, fix toast enum |
| `src/veilid/dht_context.rs` | Add force_refresh parameter |
| `src/helpers/chat_hooks.rs` | Cache DHT context |
| `src/veilid/sample_collector.rs` | Use mem::take for drain |
| `src/helpers/sync/store_trait.rs` | Add save_local_bytes variant |
| `src/components/features/chat/conversation_view.rs` | Cache identity memo, debounce typing |
| `src/veilid/sync_queue.rs` | Batch sequence number fetch |
| `src/components/auth/login_signup.rs` | Debounce credential check |
| `src/veilid/recompression_manager.rs` | Wire upgrade status |
| `src/helpers/migration.rs` | Wire upgrade status |

### New Files

| File | Purpose |
|------|---------|
| `src/components/overlays/activity_line.rs` | Ambient activity indicator |
| `src/helpers/sync/upgrade_status.rs` | Upgrade status signal |

### Deleted Files

| File | Reason |
|------|--------|
| `src/components/overlays/sync_toast.rs` | Removed — toast is interruptive, data change is sufficient |

---

## Implementation Order

1. **Phase 1: Snappy UI** (low risk, high impact)
   - Remove animations from toasts
   - Fix status bar color
   - Batch sync status writes
   - Delete SyncToast and related calls

2. **Phase 2: Activity Line** (new component)
   - Create `upgrade_status.rs` signal
   - Create `activity_line.rs` component
   - Wire into NavLayout

3. **Phase 3: Performance P0** (critical optimizations)
   - Fix double compression in dict_sync
   - Fix TOTP signal split
   - Add force_refresh parameter

4. **Phase 4: Performance P1** (important optimizations)
   - DHT context caching
   - Sample collector drain
   - Other P1 items

5. **Phase 5: Upgrade Bubbling** (wire all sources)
   - Recompression manager
   - Migration registry
   - Dict sync

---

## Testing Checklist

- [ ] Toast animations removed — errors appear instantly
- [ ] Sync toast removed — remote changes show in data, no popup
- [ ] Activity line appears during sync and upgrade
- [ ] Network status bar shows correct colors for all states
- [ ] TOTP tokens update without full re-renders
- [ ] Chat messages render without per-message signal reads
- [ ] Upgrade progress visible in activity line during recompression
