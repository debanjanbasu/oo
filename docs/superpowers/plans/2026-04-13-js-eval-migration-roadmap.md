# JS/Eval Migration Roadmap Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Reduce direct JS string evaluation in app code by migrating to Dioxus mounted APIs and declarative cross-platform UI patterns while preserving behavior.

**Architecture:** Keep platform-specific browser APIs isolated in `platform/*` and eliminate app-level `document::eval` where Dioxus typed APIs exist. Use `MountedData` for scrolling and signal-driven modal rendering instead of imperative dialog methods. Defer hard blockers (root `<html>` attribute mutation and Linux/Windows clipboard native API gaps) to a follow-up phase.

**Tech Stack:** Rust, Dioxus (router/signals/mounted events), web_sys/wasm_bindgen (WASM-only platform layer), manganis FFI for native mobile.

---

### Task 1: Baseline Inventory and Scope Freeze

**Files:**
- Modify: `docs/superpowers/plans/2026-04-13-js-eval-migration-roadmap.md`

- [ ] **Step 1: Record current eval call sites**

List and freeze these paths as baseline scope:

```text
src/main.rs:195
src/platform/share.rs:112
src/platform/share.rs:135
src/components/features/chat/conversation_view.rs:56
src/components/settings/modal.rs:36
```

- [ ] **Step 2: Define migration phases**

Document phases in this plan:

```text
P0 (this change): conversation scroll + settings delete modal + remove modal helper module.
P1 (next): clipboard fallback hardening in platform/share.rs, reduce eval usage.
P2 (later): theme root-html attribute strategy replacement for src/main.rs.
```

- [ ] **Step 3: Capture non-goals for this pass**

```text
Do not redesign global theming architecture in this pass.
Do not remove wasm web APIs for camera/share/file flows.
Do not introduce new dependencies.
```


### Task 2: Replace Conversation Auto-Scroll Eval with MountedData

**Files:**
- Modify: `src/components/features/chat/conversation_view.rs`

- [ ] **Step 1: Introduce mounted element state + imports**

Add imports and state for mounted node access:

```rust
use std::{
    cell::Cell,
    rc::Rc,
};

use dioxus::html::{
    MountedData,
    ScrollBehavior,
    geometry::PixelsVector2D,
};

let mut messages_element: Signal<Option<Rc<MountedData>>> = use_signal(|| None);
```

- [ ] **Step 2: Add helper to scroll to bottom via mounted API**

```rust
fn scroll_messages_to_bottom(element: Option<Rc<MountedData>>) {
    let Some(element) = element else {
        return;
    };
    spawn(async move {
        let Ok(size) = element.get_scroll_size().await else {
            return;
        };
        let _ = element
            .scroll(PixelsVector2D::new(0.0, size.height), ScrollBehavior::Instant)
            .await;
    });
}
```

- [ ] **Step 3: Replace `document::eval` effect with helper call**

Replace:

```rust
document::eval("let el = document.getElementById('chat-messages'); if (el) el.scrollTop = el.scrollHeight;");
```

With:

```rust
scroll_messages_to_bottom(messages_element.cloned());
```

- [ ] **Step 4: Capture mounted data from message container**

Add `onmounted` on the `chat-messages` div:

```rust
onmounted: move |event| {
    messages_element.set(Some(event.data()));
    scroll_messages_to_bottom(messages_element.cloned());
},
```


### Task 3: Replace Imperative Settings Modal Helper with Declarative State

**Files:**
- Modify: `src/components/settings/account.rs`
- Modify: `src/components/settings/mod.rs`
- Delete: `src/components/settings/modal.rs`

- [ ] **Step 1: Remove helper dependency from account page**

In `account.rs`, remove:

```rust
components::{settings::modal::use_modal_controller, shared::ThemeDropdown},
```

and keep:

```rust
components::shared::ThemeDropdown,
```

- [ ] **Step 2: Add local modal-open signal**

```rust
let mut delete_modal_open = use_signal(|| false);
```

- [ ] **Step 3: Open modal with signal on delete button**

Replace delete button click handler with:

```rust
onclick: move |_| delete_modal_open.set(true),
```

- [ ] **Step 4: Replace `<dialog id=...>` imperative close flow with conditional modal block**

Render only when open:

```rust
if delete_modal_open() {
    dialog { open: true, class: "modal modal-open", ... }
}
```

Use button/backdrop closures to close:

```rust
onclick: move |_| delete_modal_open.set(false)
```

For destructive action:

```rust
onclick: move |_| async move {
    delete_modal_open.set(false);
    deleting.set(true);
    delete_current_account().await;
}
```

- [ ] **Step 5: Remove module export and file**

In `src/components/settings/mod.rs`, remove:

```rust
pub mod modal;
```

Delete `src/components/settings/modal.rs` entirely.


### Task 4: Documentation Sync

**Files:**
- Modify: `README.md`
- Modify: `AGENTS.md`

- [ ] **Step 1: Update README settings/module notes**

Update `README.md` project tree entry from:

```text
modal.rs           # Shared settings dialog open helper (use_modal_opener)
```

to reflect removal and declarative modal usage in `account.rs`.

- [ ] **Step 2: Update AGENTS component table**

Remove `components/settings/modal.rs` row and ensure `components/settings/account.rs` description mentions declarative delete-confirm modal control.


### Task 5: Verify and Report Remaining Eval Debt

**Files:**
- Modify: `docs/superpowers/plans/2026-04-13-js-eval-migration-roadmap.md`

- [ ] **Step 1: Run compile/lint/build verification**

Run:

```bash
cargo check
cargo clippy -- -D warnings
dotenvx run -- ~/.cargo/bin/dx build --platform macos
dotenvx run -- ~/.cargo/bin/dx build --platform web
```

Expected: all pass.

- [ ] **Step 2: Re-scan eval call sites and record residual debt**

Run search and update this plan with remaining eval paths. Expected residuals after P0:

```text
src/main.rs: document::eval for root html data-theme
src/platform/share.rs: clipboard fallback eval paths
```

- [ ] **Step 3: Define immediate next execution batch (P1)**

Record concrete next files:

```text
src/platform/share.rs
src/main.rs (design discussion only unless explicit approval)
```

---

## Execution Notes (Completed 2026-04-13)

- Implemented P0 migrations:
  - `src/components/features/chat/conversation_view.rs`
    - Replaced `document::eval` chat auto-scroll with `MountedData` (`onmounted` + `get_scroll_size` + `scroll`).
  - `src/components/settings/account.rs`
    - Replaced imperative delete-confirm modal controller with declarative signal-driven modal block.
  - `src/components/settings/mod.rs`
    - Removed `modal` module export.
  - `src/components/settings/modal.rs`
    - Deleted legacy imperative dialog helper module.
  - Docs synced in `README.md` and `AGENTS.md`.

- Verification evidence:
  - `cargo check` ✅ pass
  - `cargo clippy -- -D warnings` ✅ pass
  - `dotenvx run -- ~/.cargo/bin/dx build --platform web` ✅ pass
  - `dotenvx run -- ~/.cargo/bin/dx build --platform macos` ✅ pass (one transient Swift packaging error `Directory not empty (os error 66)` on first run; retry succeeded)

- Residual eval debt after P0:

```text
src/platform/share.rs:112 (execCommand fallback)
src/platform/share.rs:135 (desktop/webview clipboard write eval)
```

- Suggested P1 execution scope:
  - `src/platform/share.rs`: remove raw `eval("document.execCommand('copy')")`, prefer direct `web_sys` invocation where possible; isolate unavoidable eval behind one narrow helper.
  - `src/main.rs`: evaluate theming strategy options for eliminating root-`<html>` mutation eval (requires UX/architecture choice).

---

## Execution Notes (P1 Update 2026-04-13)

- Implemented P1 migrations:
  - `src/platform/share.rs`
    - WASM insecure-context copy fallback now uses typed `web_sys::HtmlDocument::exec_command("copy")` instead of string `eval("document.execCommand('copy')")`.
    - Linux/Windows webview clipboard path now awaits `document::eval(...).await` to surface completion/errors instead of fire-and-forget eval call.
  - `src/main.rs` + `src/platform/theme.rs`
    - Moved root theme synchronization into `platform::theme::sync_root_data_theme`.
    - WASM path now uses typed `web_sys` (`document.documentElement.set/remove_attribute`) and no eval.
    - Native path intentionally retains eval fallback because Dioxus desktop/mobile expose no typed root-document attribute API.

- Dependency/config updates:
  - `Cargo.toml` added WASM feature `web-sys/HtmlDocument` for typed `exec_command`.

- Docs synced:
  - Added `platform/theme.rs` entries in `README.md` and `AGENTS.md`.

- Residual eval debt after P1:

```text
src/platform/share.rs:136 (native Linux/Windows webview clipboard write via document::eval)
src/platform/theme.rs:31 (native desktop/mobile root html data-theme fallback via document::eval)
```

- Note on remaining items:
  - Remaining eval use is currently constrained to native webview bridge boundaries where Dioxus lacks typed clipboard/root-document attribute APIs in this pinned revision.
