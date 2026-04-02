# Full Codebase Remediation Implementation Plan (Greenfield)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Resolve every identified bug, simplification gap, and optimization opportunity from the full codebase review without introducing regressions, using greenfield verification rules (no new tests by default).

**Architecture:** Work in waves: (1) critical correctness and data integrity fixes, (2) important reliability issues, (3) performance optimizations in hot paths, (4) simplification and convention compliance, and (5) minor-item closure. Each wave uses build/lint/manual verification before moving to the next. All fixes preserve existing Dioxus + Veilid behavior and cross-platform support.

**Tech Stack:** Rust nightly, Dioxus (router), Veilid, Automerge/autosurgeon, recapn/Cap'n Proto, Tailwind CSS v4, DaisyUI.

---

## Greenfield Policy (Authoritative for This Plan)

- Do **not** add new unit/integration tests by default.
- Do **not** require TDD/failing-test-first workflows unless explicitly requested by the user.
- Verify each task with:
  - `cargo check`
  - `cargo clippy -- -D warnings`
  - `dotenvx run -- ~/.cargo/bin/dx build --platform desktop`
  - `dotenvx run -- ~/.cargo/bin/dx build --platform web` (when web behavior is touched)
- Record concise manual verification notes per finding in closure ledger.

---

## Findings Inventory (Must All Be Closed)

### Critical
- `C1` `src/veilid/sync_manager.rs:47` `mem::forget` descriptor leak
- `C2` `src/veilid/veilid_core.rs:161` open-without-close in conversation watch path
- `C3` `src/components/settings/account.rs:16` long-lived `USER.read()` guard across render/handlers
- `C4` `src/models/chat/message.rs:52` `DeliveryState` conversion can lose `read_at`
- `C5` `src/router/helpers.rs:19` native `current_path()` always empty
- `C6` `src/helpers/crypto/biometric.rs:156` direct `tokio::task::spawn_blocking` + silent join error swallow
- `C7` `src/models/user/session_crypto.rs:14` no zeroization of key material (`KeyPair`, `SharedSecret`) on Drop — lingers in freed heap
- `C8` `src/helpers/crypto/auth.rs:45` / `src/helpers/crypto/pairing.rs:42` keypair plaintext `String` intermediate not zeroized before encryption
- `C9` `src/models/user/password.rs:41` `drop(old_hash)` doesn't zeroize Argon2 password hash bytes

### Important
- `I1` `src/main.rs:122` nav hydration reruns on any `USER` write
- `I2` `src/helpers/crypto/auth.rs:38` guard scope in network-status branch
- `I3` `src/veilid/recompression_manager.rs:140` pending-ops recompression safety risk
- `I4` `src/veilid/pending_ops.rs:160` enqueue TOCTOU dedup race
- `I5` `src/veilid/table_store.rs:93` open-table cache race
- `I6` `src/models/user/auth.rs:99` remembered-user hydration should degrade to `Ok(None)` on corrupt data
- `I7` `src/models/totp.rs:169` local add path misses `last_updated`
- `I8` `src/models/chat/contact.rs:74` inconsistent timestamp source for `last_updated`
- `I9` `src/components/settings/security/password_change.rs:116` fragile string-based error matching
- `I10` `src/components/shared/qr_scanner_overlay.rs` camera stream cleanup on unmount (WASM)
- `I11` `src/helpers/platform/share.rs:105` `expect_throw` in delayed cleanup
- `I12` `src/helpers/migration.rs:121` dead-code allow policy violation
- `I13` `src/helpers/validation/post_register.rs:48` `unreachable!()` panic in deny-panic project
- `I14` `src/veilid/veilid_core.rs:221-222` silent `let _ =` on active `reestablish_watches` open/watch errors — stale data with zero indication
- `I15` `src/veilid/dht_watcher.rs:132-138` `pull_child` silently swallows DHT/local-load errors with `let Ok(...) else { return false }`
- `I16` `src/veilid/compression.rs:125-136` dictionary eviction can remove in-use versions before recompression completes (MAX_DICT_VERSIONS=5)
- `I17` `src/veilid/dict_trainer.rs:67,71` completely silent error suppression on `maybe_train()` (two call sites)
- `I18` `src/models/pending_operation.rs:76` `fetch_add(Ordering::Relaxed)` can produce duplicate IDs on weakly-ordered architectures
- `I19` `src/models/pending_operation.rs:31` `seed_next_id` with Relaxed ordering races with `new()`
- `I20` `src/models/chat/conversation.rs` Cap'n Proto schema missing `typing_at`, `read_up_to`, `read_at` fields — schema drift from Rust struct
- `I21` `src/models/app_state.rs:98` `unwrap_or_default()` silently swallows Cap'n Proto read errors for `last_active_route`
- `I22` `src/models/user/pairing.rs:55-58` version 2 decode path byte collides version marker with zstd magic trigger

### Optimizations
- `O1` `src/router/nav_layout.rs:217` full-layout rerenders during drag
- `O2` `src/router/nav_layout.rs:42` redundant writes when `from == to`
- `O3` `src/models/chat/message.rs:101` O(n) dedup + O(n log n) full sort per insert
- `O4` `src/components/features/totp.rs` tick resource self-subscription risk
- `O5` `src/veilid/dht_sync.rs:201` avoid repeated allocation in key comparisons
- `O6` `src/veilid/pattern_extractor.rs:118-119` O(n²) byte-offset computation in emoji extraction — re-iterates all preceding chars per emoji
- `O7` `src/veilid/dht_store.rs:200,202` double copy in `store_unencrypted` — `data.to_vec()` then `compressed.to_vec()`
- `O8` `src/models/chat/message.rs:228-232` `generate_id` uses `std::process::id()` syscall on every message — should cache in `OnceLock`
- `O9` `src/helpers/sync/store_trait.rs:195` `merge_by_key` builds full `HashMap` on every merge — expensive for large lists
- `O10` `src/models/chat/conversation.rs:131` `key()` closure clones `String` for every item in merge

### Simplification/Compliance
- `S1` `src/veilid/sync_queue.rs` full crate paths in function body
- `S2` `src/veilid/compression.rs:179` silent `unwrap_or(1)` fallback
- `S3` `src/veilid/dict_trainer.rs:63` non-idiomatic error handling expression
- `S4` `src/veilid/sample_collector.rs:149` `unused_self` allow
- `S5` `src/models/sync.rs:78` redundant `TryFrom<&str>` impl
- `S6` model pack/unpack cast truncation handling consistency
- `S7` `src/helpers/chat_hooks.rs:44` simplify boolean expression
- `S8` `src/components/settings/security/mod.rs:39` static data in mutable signal
- `S9` `src/components/auth/login_signup.rs` redundant generation guard path
- `S10` `src/router/nav_layout.rs:59` duplicated route parser logic
- `S11` `src/helpers/sync/sync_status.rs:47` read-then-write pattern
- `S12` `src/veilid/pending_ops.rs:348` avoid `Arc<str>` alloc in hot lookup
- `S13` `src/veilid/veilid_core.rs:183` silent `let _ =` on non-fatal ops
- `S14` `src/veilid/veilid_core.rs:121-129` broken indentation in `get_veilid_api` closure body
- `S15` `src/veilid/dht_watcher.rs:72-77,90-92` inconsistent indentation in `handle_dht_change`
- `S16` `src/veilid/dht_context.rs:47-53` inconsistent indentation in else branch
- `S17` `src/veilid/sync_queue.rs:198-228` mixed indentation (0-space, tabs vs 4-space) across sync methods
- `S18` `src/veilid/startup.rs:9,15` uses `{:?}` (Debug) format for error display instead of `{e}`
- `S19` `src/veilid/task_orchestrator.rs:53` silent discard on `watch::send` — should log teardown anomaly
- `S20` `src/components/settings/security/mod.rs:44` nested crate path in function body (`crate::models::user::User::biometrics_enabled`)
- `S21` `src/components/shared/glitch_text.rs:37` nested crate path in function body (`crate::helpers::encryption::get_cached_async_crypto_system`)
- `S22` `src/components/overlays/activity_modal.rs:231` oversized `text-2xl` icon class (should be `text-lg` per sizing convention)
- `S23` `src/models/user/onboarding.rs:36-42` nested full paths in function body — convention violation
- `S24` `src/models/app_state.rs:43-46,154-157,168-170` inline `dioxus::logger::tracing::warn!` instead of top-level import
- `S25` `src/helpers/chat.rs:201` inline `dioxus::logger::tracing::warn!` instead of top-level import
- `S26` DHT sync path proliferation — `sync_profile`, `sync_security`, `sync_profile_and_security`, `sync_child`, `sync_to_dht`, `save_local_then_enqueue`, `save_local_then_sync` can be unified into `SyncMode` enum + single `sync()` method on `DhtSyncable` trait

### Minor Backlog (M1-M33)
- `M1` `src/veilid/sync_queue.rs` indentation/shadowed `now` readability
- `M2` `src/veilid/config.rs` macOS env lookup ordering clarity
- `M3` `src/veilid/sample_collector.rs` hand-rolled LRU complexity/perf note
- `M4` `src/veilid/training_queue.rs` avoid extra `String` clones in set dedup
- `M5` `src/veilid/dht_sync.rs` nav label conversion allocation micro-opt
- `M6` `src/components/auth/pin_gate.rs` repeated username extraction/clones
- `M7` `src/components/settings/security/pin_change.rs` repeated `draft.read()`/clone in render
- `M8` `src/components/settings/security/password_change.rs` repeated `draft.read()`/clone in render
- `M9` `src/components/overlays/post_register.rs` derived values should be memoized/reactive
- `M10` `src/components/overlays/activity_modal.rs` multiple long-lived global signal guards
- `M11` `src/components/overlays/activity_bar.rs` same signal-guard pattern
- `M12` `src/components/features/chat/chat_list.rs` resource re-run on modal open/close
- `M13` `src/components/shared/qr_share_card.rs` large string clone pressure in closures
- `M14` `src/components/features/chat/conversation_view.rs` non-visual throttling state causes rerender
- `M15` `src/components/shared/glitch_text.rs` initialization read semantics
- `M16` `src/components/settings/profile.rs` visual-only signal can be CSS/native
- `M17` `src/router/helpers.rs` callback initialization simplification
- `M18` `src/router/helpers.rs` route persistence clone overhead
- `M19` `src/helpers/validation/pairing.rs` loose `data=` detection
- `M20` `src/helpers/totp.rs` custom percent decode maintenance trade-off
- `M21` `src/helpers/hooks.rs` idle countdown polling design
- `M22` `src/models/user/pairing.rs` avoid redundant conversion chain for `Arc<str>`
- `M23` general formatting/style consistency and small clone-elision opportunities
- `M24` `src/veilid/pattern_extractor.rs:99-107` ZWJ skip loop can consume non-emoji chars into sequence
- `M25` `src/veilid/dht_sync.rs:307-312` `tokio::try_join!` loses context on which subkey failed — add `.context("subkey N")`
- `M26` `src/helpers/hooks.rs:17-18` countdown timer reads signal twice per tick — race causes extra 1s delay
- `M27` `src/helpers/platform/qr.rs:23` `qr_width as u32` unchecked cast
- `M28` `src/models/totp.rs:155-156` `unwrap_or` defaults for `u32::try_from` silently replaces overflow
- `M29` `src/components/overlays/activity_modal.rs:167,175` for loops without `key` prop in rsx
- `M30` `src/components/features/chat/conversation_view.rs:65` for loop without `key` prop in rsx
- `M31` `src/components/features/chat/chat_list.rs:127` for loop without `key` prop in rsx
- `M32` `src/models/chat/message.rs:228` `generate_id` caches PID via `OnceLock` (linked to O8)
- `M33` `src/models/app_state.rs:178-181` `unwrap_or(u32::MAX)` silently truncates list length

---

## Closure Matrix (ID -> Task -> Verification)

| ID Group | Task | Primary Verification | Additional Manual Verification |
|---|---|---|---|
| `C1-C2` | Task 2 | `cargo check`, `cargo clippy -- -D warnings` | Watch/open/close lifecycle reviewed via logs and targeted runtime scenario |
| `C3-C6` | Task 3 | `cargo check`, `cargo clippy -- -D warnings` | Account/logout path and biometric error path exercised manually |
| `C7-C9` | Task 3b | `cargo check`, `cargo clippy -- -D warnings` | Verify zeroize on drop with debug logging in dev build |
| `I1-I2`, `S10`, `M17-M18` | Task 4 | `cargo check`, `cargo clippy -- -D warnings` | Route persistence/hydration exercised via login->navigate->restart flow |
| `I3-I5`, `S12-S13`, `M1` | Task 5 | `cargo check`, `cargo clippy -- -D warnings` | Pending-op enqueue/retry flow exercised under repeated updates |
| `I14-I17` | Task 5b | `cargo check`, `cargo clippy -- -D warnings` | DHT watch re-establish, pull_child, dict training log output verified |
| `I18-I19` | Task 5c | `cargo check`, `cargo clippy -- -D warnings` | Pending op ID uniqueness verified via concurrent enqueue scenario |
| `I6-I8`, `O3`, `M22` | Task 6 | `cargo check`, `cargo clippy -- -D warnings` | Auth hydration + chat/totp merge scenarios verified manually |
| `I20-I22` | Task 6b | `cargo check`, `cargo clippy -- -D warnings` | Schema alignment and pairing decode verified |
| `I9-I10`, `M6-M16`, `M29-M31` | Task 7 | `cargo check`, `cargo clippy -- -D warnings` | Camera teardown on overlay close/unmount verified on web target |
| `I11-I13`, `M19-M21` | Task 8 | `cargo check`, `cargo clippy -- -D warnings` | Share cleanup/validation edge cases run manually |
| `O1-O2`, `O4-O5`, `S11` | Task 9 | `cargo check`, `cargo clippy -- -D warnings` | Drag performance and TOTP tick behavior manually checked |
| `O6-O10` | Task 9b | `cargo check`, `cargo clippy -- -D warnings` | Emoji extraction perf, message ID generation, merge perf verified |
| `S1-S9`, `M2-M5`, `M23` | Task 10 | `cargo check`, `cargo clippy -- -D warnings` | Behavior parity checked against baseline flows |
| `S14-S26` | Task 10b | `cargo check`, `cargo clippy -- -D warnings` | Formatting, imports, convention compliance verified |
| `M1-M33` closure | Task 11 | `cargo check`, `cargo clippy -- -D warnings`, `cargo test` | Every minor ID has `Fixed` or `Not Applicable` rationale |

---

## File Structure and Ownership Map

- `src/veilid/*`: record lifecycle, dedup/indexing, retry semantics, non-fatal logging
- `src/models/*`: serialization, merge determinism, timestamps, local-vs-remote conflict behavior
- `src/helpers/*`: runtime safety, cross-platform cleanup, panic-free validation
- `src/router/*` + `src/main.rs`: route hydration/restore semantics, drag performance, persistence
- `src/components/*`: signal guard lifetimes, reactive correctness, render-loop efficiency
- `docs/superpowers/reviews/2026-04-02-findings-closure.md` (create): closure ledger (`ID -> status -> commit -> manual verify note`)

---

### Task 1: Establish Closure Ledger and Baseline

**Files:**
- Create: `docs/superpowers/reviews/2026-04-02-findings-closure.md`
- Modify: `docs/superpowers/plans/2026-04-02-full-codebase-remediation-plan.md` (checkbox updates only)

- [ ] **Step 1: Create closure ledger with all IDs (`C1..C6`, `I1..I13`, `O1..O5`, `S1..S13`, `M1..M23`)**
- [ ] **Step 2: Capture baseline verification outputs**
  - Run: `cargo check`
  - Run: `cargo clippy -- -D warnings`
  - Run: `cargo test`
  - Run: `dotenvx run -- ~/.cargo/bin/dx build --platform desktop`
- [ ] **Step 3: Record baseline pass/fail + notable warnings in closure ledger**
- [ ] **Step 4: Commit**
  - `git add docs/superpowers/reviews/2026-04-02-findings-closure.md docs/superpowers/plans/2026-04-02-full-codebase-remediation-plan.md`
  - `git commit -m "docs: initialize greenfield remediation closure ledger"`

### Task 2: Fix Critical Veilid Lifecycle Defects (`C1`, `C2`)

**Files:**
- Modify: `src/veilid/sync_manager.rs`
- Modify: `src/veilid/veilid_core.rs`
- Modify: `docs/superpowers/reviews/2026-04-02-findings-closure.md`

- [ ] **Step 1: Implement minimal fixes**
  - Replace `mem::forget` with scoped descriptor handling.
  - Ensure `open_dht_record` failure short-circuits watch setup.
  - Ensure watch setup failure closes previously opened record.
  - Replace silent non-fatal cleanup swallow with `warn!` where required.
- [ ] **Step 2: Verify compile/lint/build**
  - Run: `cargo check`
  - Run: `cargo clippy -- -D warnings`
  - Run: `dotenvx run -- ~/.cargo/bin/dx build --platform desktop`
- [ ] **Step 3: Manual verification**
  - Trigger watch start with an invalid key/forced failure path and verify cleanup logs indicate close attempts.
- [ ] **Step 4: Update closure ledger (`C1`, `C2`)**
- [ ] **Step 5: Commit**
  - `git add src/veilid/sync_manager.rs src/veilid/veilid_core.rs docs/superpowers/reviews/2026-04-02-findings-closure.md`
  - `git commit -m "fix(veilid): close lifecycle gaps in descriptor and watch paths"`

### Task 3: Fix Critical UI/Model/Router/Helper Defects (`C3`, `C4`, `C5`, `C6`)

**Files:**
- Modify: `src/components/settings/account.rs`
- Modify: `src/models/chat/message.rs`
- Modify: `src/router/helpers.rs`
- Modify: `src/helpers/crypto/biometric.rs`
- Modify: `docs/superpowers/reviews/2026-04-02-findings-closure.md`

- [ ] **Step 1: Implement minimal fixes**
  - Drop long-lived `USER.read()` guard before rendering in account component.
  - Remove or replace lossy `DeliveryState` conversion path.
  - Implement native-safe `current_path()` behavior or remove dead compare paths and adjust callers.
  - Replace direct `tokio::task::spawn_blocking` usage with helper convention and explicit join-error logging.
- [ ] **Step 2: Verify compile/lint/build**
  - Run: `cargo check`
  - Run: `cargo clippy -- -D warnings`
  - Run: `dotenvx run -- ~/.cargo/bin/dx build --platform desktop`
- [ ] **Step 3: Manual verification**
  - Account page render/logout/delete flows work without stale-lock behavior.
  - Route restore behaves correctly on native startup.
  - Biometric failure paths log actionable errors.
- [ ] **Step 4: Update closure ledger (`C3-C6`)**
- [ ] **Step 5: Commit**
  - `git add src/components/settings/account.rs src/models/chat/message.rs src/router/helpers.rs src/helpers/crypto/biometric.rs docs/superpowers/reviews/2026-04-02-findings-closure.md`
  - `git commit -m "fix: resolve critical guard, routing, delivery-state, and biometric issues"`

### Task 4: Fix Important Routing/Auth Reliability (`I1`, `I2`, `S10`, `M17`, `M18`)

**Files:**
- Modify: `src/main.rs`
- Modify: `src/helpers/crypto/auth.rs`
- Modify: `src/router/nav_layout.rs`
- Modify: `src/router/helpers.rs`
- Modify: `docs/superpowers/reviews/2026-04-02-findings-closure.md`

- [ ] **Step 1: Implement minimal fixes**
  - Hydrate nav state only when username identity changes.
  - Reduce signal-guard scope in auth helper.
  - Replace/align manual route parsing with router-native mapping.
  - Simplify callback initialization and reduce clone churn on route persistence.
- [ ] **Step 2: Verify compile/lint/build**
  - Run: `cargo check`
  - Run: `cargo clippy -- -D warnings`
  - Run: `dotenvx run -- ~/.cargo/bin/dx build --platform desktop`
- [ ] **Step 3: Manual verification**
  - Login, reorder nav, navigate, restart app; confirm persisted order/route and no unintended overwrite.
- [ ] **Step 4: Update closure ledger (`I1`, `I2`, `S10`, `M17`, `M18`)**
- [ ] **Step 5: Commit**
  - `git add src/main.rs src/helpers/crypto/auth.rs src/router/nav_layout.rs src/router/helpers.rs docs/superpowers/reviews/2026-04-02-findings-closure.md`
  - `git commit -m "fix(router): stabilize hydration triggers and simplify route persistence paths"`

### Task 5: Fix Important Veilid Data Safety/Concurrency (`I3`, `I4`, `I5`, `S12`, `S13`, `M1`)

**Files:**
- Modify: `src/veilid/recompression_manager.rs`
- Modify: `src/veilid/pending_ops.rs`
- Modify: `src/veilid/table_store.rs`
- Modify: `src/veilid/veilid_core.rs`
- Modify: `src/veilid/sync_queue.rs`
- Modify: `docs/superpowers/reviews/2026-04-02-findings-closure.md`

- [ ] **Step 1: Implement minimal fixes**
  - Exclude/guard pending ops table from unsafe recompression path.
  - Make enqueue dedup update atomic to close TOCTOU window.
  - Use `DashMap` entry pattern to avoid duplicate opens.
  - Replace hot-path `Arc<str>` construction in lookup path.
  - Replace silent non-fatal `let _ =` with `warn!` where policy requires.
  - Clean loop indentation/shadowing for maintainability.
- [ ] **Step 2: Verify compile/lint/build**
  - Run: `cargo check`
  - Run: `cargo clippy -- -D warnings`
  - Run: `dotenvx run -- ~/.cargo/bin/dx build --platform desktop`
- [ ] **Step 3: Manual verification**
  - Exercise repeated pending-op enqueue/retry cycles and ensure no duplicate-open/log corruption signs.
- [ ] **Step 4: Update closure ledger (`I3`, `I4`, `I5`, `S12`, `S13`, `M1`)**
- [ ] **Step 5: Commit**
  - `git add src/veilid/recompression_manager.rs src/veilid/pending_ops.rs src/veilid/table_store.rs src/veilid/veilid_core.rs src/veilid/sync_queue.rs docs/superpowers/reviews/2026-04-02-findings-closure.md`
  - `git commit -m "fix(veilid): harden recompression, dedup atomicity, and table cache concurrency"`

### Task 6: Fix Important Model Consistency (`I6`, `I7`, `I8`, `O3`, `M22`)

**Files:**
- Modify: `src/models/user/auth.rs`
- Modify: `src/models/totp.rs`
- Modify: `src/models/chat/contact.rs`
- Modify: `src/models/chat/message.rs`
- Modify: `src/models/user/pairing.rs`
- Modify: `docs/superpowers/reviews/2026-04-02-findings-closure.md`

- [ ] **Step 1: Implement minimal fixes**
  - Remembered-user hydration degrades to `Ok(None)` on corrupted local credentials.
  - TOTP add path updates `last_updated` deterministically.
  - Contact add path uses same timestamp semantics as merge path.
  - Message insert path avoids full re-sort while preserving order/dedup behavior.
  - Pairing model conversion chain uses direct/clean `Arc<str>` conversion.
- [ ] **Step 2: Verify compile/lint/build**
  - Run: `cargo check`
  - Run: `cargo clippy -- -D warnings`
  - Run: `dotenvx run -- ~/.cargo/bin/dx build --platform desktop`
- [ ] **Step 3: Manual verification**
  - Validate auth recovery path after intentionally invalid remembered hash.
  - Add/update TOTP/contact/chat entries and confirm timestamp/order behavior.
- [ ] **Step 4: Update closure ledger (`I6`, `I7`, `I8`, `O3`, `M22`)**
- [ ] **Step 5: Commit**
  - `git add src/models/user/auth.rs src/models/totp.rs src/models/chat/contact.rs src/models/chat/message.rs src/models/user/pairing.rs docs/superpowers/reviews/2026-04-02-findings-closure.md`
  - `git commit -m "fix(models): preserve consistency across remembered auth, timestamps, and message ordering"`

### Task 7: Fix Important Component Reliability (`I9`, `I10`, `M6..M16` subset)

**Files:**
- Modify: `src/components/settings/security/password_change.rs`
- Modify: `src/components/shared/qr_scanner_overlay.rs`
- Modify: `src/components/auth/pin_gate.rs`
- Modify: `src/components/settings/security/pin_change.rs`
- Modify: `src/components/settings/security/mod.rs`
- Modify: `src/components/overlays/post_register.rs`
- Modify: `src/components/overlays/activity_modal.rs`
- Modify: `src/components/overlays/activity_bar.rs`
- Modify: `src/components/features/chat/chat_list.rs`
- Modify: `src/components/shared/qr_share_card.rs`
- Modify: `src/components/features/chat/conversation_view.rs`
- Modify: `src/components/shared/glitch_text.rs`
- Modify: `src/components/settings/profile.rs`
- Modify: `docs/superpowers/reviews/2026-04-02-findings-closure.md`

- [ ] **Step 1: Implement minimal fixes**
  - Replace string-matching error handling with typed/structured mapping path.
  - Ensure camera stream tracks are stopped on cancel, error, and unmount.
  - Reduce repeated signal reads/clones in render paths.
  - Move visual-only toggles to native HTML/CSS where safe.
  - Reduce non-visual state updates that trigger avoidable rerenders.
- [ ] **Step 2: Verify compile/lint/build**
  - Run: `cargo check`
  - Run: `cargo clippy -- -D warnings`
  - Run: `dotenvx run -- ~/.cargo/bin/dx build --platform desktop`
  - Run: `dotenvx run -- ~/.cargo/bin/dx build --platform web`
- [ ] **Step 3: Manual verification**
  - Web: start scanner, close/unmount overlay, verify camera indicator turns off.
  - Security forms: wrong-password flow still shows user-facing inline error.
  - Chat/add-contact UI remains functionally identical.
- [ ] **Step 4: Update closure ledger (`I9`, `I10`, `M6..M16`)**
- [ ] **Step 5: Commit**
  - `git add src/components/settings/security/password_change.rs src/components/shared/qr_scanner_overlay.rs src/components/auth/pin_gate.rs src/components/settings/security/pin_change.rs src/components/settings/security/mod.rs src/components/overlays/post_register.rs src/components/overlays/activity_modal.rs src/components/overlays/activity_bar.rs src/components/features/chat/chat_list.rs src/components/shared/qr_share_card.rs src/components/features/chat/conversation_view.rs src/components/shared/glitch_text.rs src/components/settings/profile.rs docs/superpowers/reviews/2026-04-02-findings-closure.md`
  - `git commit -m "fix(ui): harden component error paths and streamline reactive state usage"`

### Task 8: Fix Important Helper Safety/Policy (`I11`, `I12`, `I13`, `M19`, `M20`, `M21`)

**Files:**
- Modify: `src/helpers/platform/share.rs`
- Modify: `src/helpers/migration.rs`
- Modify: `src/helpers/validation/post_register.rs`
- Modify: `src/helpers/validation/pairing.rs`
- Modify: `src/helpers/totp.rs`
- Modify: `src/helpers/hooks.rs`
- Modify: `docs/superpowers/reviews/2026-04-02-findings-closure.md`

- [ ] **Step 1: Implement minimal fixes**
  - Replace panic-prone cleanup path with guarded non-panicking behavior.
  - Remove dead-code allow via wiring or deletion (per policy).
  - Replace `unreachable!()` runtime branch with safe failure path.
  - Tighten `oo://pair` query validation.
  - Decide and document custom percent decoder retention/replacement.
  - Keep countdown idle behavior intentional and documented.
- [ ] **Step 2: Verify compile/lint/build**
  - Run: `cargo check`
  - Run: `cargo clippy -- -D warnings`
  - Run: `dotenvx run -- ~/.cargo/bin/dx build --platform desktop`
  - Run: `dotenvx run -- ~/.cargo/bin/dx build --platform web` (if touched behavior is web-visible)
- [ ] **Step 3: Manual verification**
  - Validate malformed pairing links rejected correctly.
  - Validate invalid DOB input paths fail gracefully with no panic.
- [ ] **Step 4: Update closure ledger (`I11`, `I12`, `I13`, `M19`, `M20`, `M21`)**
- [ ] **Step 5: Commit**
  - `git add src/helpers/platform/share.rs src/helpers/migration.rs src/helpers/validation/post_register.rs src/helpers/validation/pairing.rs src/helpers/totp.rs src/helpers/hooks.rs docs/superpowers/reviews/2026-04-02-findings-closure.md`
  - `git commit -m "fix(helpers): remove panic-prone paths and align policy compliance"`

### Task 9: Performance Wave (`O1`, `O2`, `O4`, `O5`, `S11`)

**Files:**
- Modify: `src/router/nav_layout.rs`
- Modify: `src/components/features/totp.rs`
- Modify: `src/veilid/dht_sync.rs`
- Modify: `src/helpers/sync/sync_status.rs`
- Modify: `docs/superpowers/reviews/2026-04-02-findings-closure.md`

- [ ] **Step 1: Implement optimizations**
  - Reduce full-layout drag rerender churn.
  - Avoid redundant write on no-op displacement.
  - Remove self-triggered tick dependency pattern.
  - Elide repeated key-comparison allocation.
  - Use `with_mut` transitions for sync status.
- [ ] **Step 2: Verify compile/lint/build**
  - Run: `cargo check`
  - Run: `cargo clippy -- -D warnings`
  - Run: `dotenvx run -- ~/.cargo/bin/dx build --platform desktop`
- [ ] **Step 3: Manual verification**
  - Drag nav items on desktop/mobile emulation and confirm smoothness, no reorder glitches.
  - Observe TOTP countdown remains stable after refactor.
- [ ] **Step 4: Update closure ledger (`O1`, `O2`, `O4`, `O5`, `S11`)**
- [ ] **Step 5: Commit**
  - `git add src/router/nav_layout.rs src/components/features/totp.rs src/veilid/dht_sync.rs src/helpers/sync/sync_status.rs docs/superpowers/reviews/2026-04-02-findings-closure.md`
  - `git commit -m "perf: reduce rerenders and allocation churn in nav, totp, and dht paths"`

### Task 10: Simplification Wave (`S1..S9`, `M2-M5`, `M23`)

**Files:**
- Modify: `src/veilid/sync_queue.rs`
- Modify: `src/veilid/compression.rs`
- Modify: `src/veilid/dict_trainer.rs`
- Modify: `src/veilid/sample_collector.rs`
- Modify: `src/models/sync.rs`
- Modify: `src/models/chat/message.rs`
- Modify: `src/models/chat/contact.rs`
- Modify: `src/models/chat/conversation.rs`
- Modify: `src/models/totp.rs`
- Modify: `src/helpers/chat_hooks.rs`
- Modify: `src/components/settings/security/mod.rs`
- Modify: `src/components/auth/login_signup.rs`
- Modify: `src/veilid/config.rs`
- Modify: `docs/superpowers/reviews/2026-04-02-findings-closure.md`

- [ ] **Step 1: Implement behavior-preserving simplifications**
  - Import-hoisting and path cleanup.
  - Warn on version parse fallback.
  - Remove redundant impls and lint allows.
  - Consolidate cast handling helpers.
  - Replace verbose boolean/static-signal patterns.
  - Clarify env ordering and collector trade-offs.
- [ ] **Step 2: Verify compile/lint/build**
  - Run: `cargo check`
  - Run: `cargo clippy -- -D warnings`
  - Run: `dotenvx run -- ~/.cargo/bin/dx build --platform desktop`
- [ ] **Step 3: Manual verification**
  - Run baseline flows (login, pairing, nav reorder, TOTP add, chat open) and compare behavior parity.
- [ ] **Step 4: Update closure ledger (`S1..S9`, `M2-M5`, `M23`)**
- [ ] **Step 5: Commit**
  - `git add src/veilid/sync_queue.rs src/veilid/compression.rs src/veilid/dict_trainer.rs src/veilid/sample_collector.rs src/models/sync.rs src/models/chat/message.rs src/models/chat/contact.rs src/models/chat/conversation.rs src/models/totp.rs src/helpers/chat_hooks.rs src/components/settings/security/mod.rs src/components/auth/login_signup.rs src/veilid/config.rs docs/superpowers/reviews/2026-04-02-findings-closure.md`
  - `git commit -m "refactor: simplify patterns and enforce style/compliance conventions"`

### Task 11: Minor Backlog Closure (`M1..M23` final)

**Files:**
- Modify: relevant files from minor list
- Modify: `docs/superpowers/reviews/2026-04-02-findings-closure.md`

- [ ] **Step 1: Triage each minor ID to `fix-now`, `not-applicable`, or `superseded`**
- [ ] **Step 2: Apply all `fix-now` items**
- [ ] **Step 3: For `not-applicable`, record rationale and evidence**
- [ ] **Step 4: Verify compile/lint/build**
  - Run: `cargo check`
  - Run: `cargo clippy -- -D warnings`
  - Run: `dotenvx run -- ~/.cargo/bin/dx build --platform desktop`
- [ ] **Step 5: Commit (explicit file list only)**
  - `git add docs/superpowers/reviews/2026-04-02-findings-closure.md src/veilid/sync_queue.rs src/veilid/config.rs src/veilid/sample_collector.rs src/veilid/training_queue.rs src/veilid/dht_sync.rs src/components/auth/pin_gate.rs src/components/settings/security/pin_change.rs src/components/settings/security/password_change.rs src/components/overlays/post_register.rs src/components/overlays/activity_modal.rs src/components/overlays/activity_bar.rs src/components/features/chat/chat_list.rs src/components/shared/qr_share_card.rs src/components/features/chat/conversation_view.rs src/components/shared/glitch_text.rs src/components/settings/profile.rs src/router/helpers.rs src/helpers/validation/pairing.rs src/helpers/totp.rs src/helpers/hooks.rs src/models/user/pairing.rs`
  - `git commit -m "chore: close minor backlog findings from full review"`

### Task 3b: Fix Critical Key Material Zeroization (`C7`, `C8`, `C9`)

**Files:**
- Modify: `Cargo.toml` (add `zeroize` dependency)
- Modify: `src/models/user/session_crypto.rs`
- Modify: `src/helpers/crypto/auth.rs`
- Modify: `src/helpers/crypto/pairing.rs`
- Modify: `src/models/user/password.rs`

- [ ] **Step 1: Add `zeroize` crate dependency**
  - `cargo add zeroize --features derive`
- [ ] **Step 2: Implement `ZeroizeOnDrop` for `SessionCrypto` wrapper fields**
  - Wrap `KeyPair`/`SharedSecret` in a newtype that implements `Drop` with zeroization
  - Zeroize intermediate plaintext `String`/`Vec<u8>` after encryption in auth.rs and pairing.rs
  - Zeroize old password hash in password.rs after comparison
- [ ] **Step 3: Verify compile/lint/build**
  - Run: `cargo check`
  - Run: `cargo clippy -- -D warnings`
- [ ] **Step 4: Commit**
  - `git commit -m "security: zeroize key material and password hashes on drop"`

### Task 5b: Fix Veilid Silent Error Suppression (`I14`, `I15`, `I16`, `I17`)

**Files:**
- Modify: `src/veilid/veilid_core.rs`
- Modify: `src/veilid/dht_watcher.rs`
- Modify: `src/veilid/compression.rs`
- Modify: `src/veilid/dict_trainer.rs`

- [ ] **Step 1: Implement fixes**
  - `I14`: Replace `let _ =` on `open_dht_record`/`watch_dht_values` in `reestablish_watches` with `warn!` on error and short-circuit
  - `I15`: Add `warn!` logging before `return false` in `pull_child` DHT/local-load error paths
  - `I16`: Guard dictionary eviction — check if recompression is pending for the version being evicted, or increase `MAX_DICT_VERSIONS` with comment
  - `I17`: Replace `let _ = maybe_train().await` with `if let Err(e) = maybe_train().await { warn!(...) }`
- [ ] **Step 2: Verify compile/lint/build**
  - Run: `cargo check`
  - Run: `cargo clippy -- -D warnings`
- [ ] **Step 3: Commit**
  - `git commit -m "fix(veilid): add warn! logging for silent error suppression in watch, pull, and training paths"`

### Task 5c: Fix Pending Operation ID Ordering (`I18`, `I19`)

**Files:**
- Modify: `src/models/pending_operation.rs`

- [ ] **Step 1: Change `Ordering::Relaxed` to `Ordering::AcqRel` on `fetch_add` and `fetch_max`**
- [ ] **Step 2: Verify compile/lint/build**
  - Run: `cargo check`
  - Run: `cargo clippy -- -D warnings`
- [ ] **Step 3: Commit**
  - `git commit -m "fix(models): use AcqRel ordering for pending operation ID generation"`

### Task 6b: Fix Model Schema Drift and Decode Safety (`I20`, `I21`, `I22`)

**Files:**
- Modify: `src/schemas/chat.capnp`
- Modify: `src/models/chat/conversation.rs`
- Modify: `src/models/app_state.rs`
- Modify: `src/models/user/pairing.rs`

- [ ] **Step 1: Implement fixes**
  - `I20`: Add missing `typing_at`, `read_up_to`, `read_at` fields to `ConversationMeta` in `chat.capnp` and update pack/unpack
  - `I21`: Replace `unwrap_or_default()` with logged fallback for corrupted `last_active_route`
  - `I22`: Add explicit version-byte check before zstd detection in pairing decode to decouple version from compression magic
- [ ] **Step 2: Verify compile/lint/build**
  - Run: `cargo check`
  - Run: `cargo clippy -- -D warnings`
- [ ] **Step 3: Commit**
  - `git commit -m "fix(models): align capnp schema with Rust structs and harden decode paths"`

### Task 9b: Performance Wave 2 — Hot Paths (`O6`, `O7`, `O8`, `O9`, `O10`)

**Files:**
- Modify: `src/veilid/pattern_extractor.rs`
- Modify: `src/veilid/dht_store.rs`
- Modify: `src/models/chat/message.rs`
- Modify: `src/helpers/sync/store_trait.rs`
- Modify: `src/models/chat/conversation.rs`

- [ ] **Step 1: Implement optimizations**
  - `O6`: Replace O(n²) byte-offset recomputation with running counter in emoji extraction
  - `O7`: Avoid double `.to_vec()` copy in `store_unencrypted` — accept `&[u8]` or pass `Bytes` through
  - `O8`: Cache `std::process::id()` in `OnceLock<u32>` for `generate_id`
  - `O9`: Use `BTreeMap` or pre-sorted merge in `merge_by_key` for large lists
  - `O10`: Use `&str`/`Cow` instead of cloning `String` in conversation merge `key()` closure
- [ ] **Step 2: Verify compile/lint/build**
  - Run: `cargo check`
  - Run: `cargo clippy -- -D warnings`
- [ ] **Step 3: Commit**
  - `git commit -m "perf: optimize emoji extraction, DHT store copies, message ID gen, and merge allocations"`

### Task 10b: Convention Compliance Wave 2 (`S14`–`S26`, `M24`–`M33`)

**Files:**
- Modify: `src/veilid/veilid_core.rs` (S14)
- Modify: `src/veilid/dht_watcher.rs` (S15)
- Modify: `src/veilid/dht_context.rs` (S16)
- Modify: `src/veilid/sync_queue.rs` (S17)
- Modify: `src/veilid/startup.rs` (S18)
- Modify: `src/veilid/task_orchestrator.rs` (S19)
- Modify: `src/components/settings/security/mod.rs` (S20)
- Modify: `src/components/shared/glitch_text.rs` (S21)
- Modify: `src/components/overlays/activity_modal.rs` (S22, M29)
- Modify: `src/models/user/onboarding.rs` (S23)
- Modify: `src/models/app_state.rs` (S24, M33)
- Modify: `src/helpers/chat.rs` (S25)
- Modify: `src/veilid/pattern_extractor.rs` (M24)
- Modify: `src/veilid/dht_sync.rs` (M25)
- Modify: `src/helpers/hooks.rs` (M26)
- Modify: `src/helpers/platform/qr.rs` (M27)
- Modify: `src/models/totp.rs` (M28)
- Modify: `src/components/features/chat/conversation_view.rs` (M30)
- Modify: `src/components/features/chat/chat_list.rs` (M31)

- [ ] **Step 1: Fix all formatting/indentation issues (S14–S17)**
  - Reformat `get_veilid_api` closure, `handle_dht_change`, `dht_context` else branch, sync methods to consistent 4-space indent
- [ ] **Step 2: Fix convention violations (S18–S25)**
  - Replace `{:?}` with `{e}` in startup.rs
  - Add `warn!` to task_orchestrator watch::send failure
  - Hoist nested crate paths to `use` statements in security/mod.rs, glitch_text.rs, onboarding.rs
  - Fix oversized text class in activity_modal.rs
  - Hoist inline `dioxus::logger::tracing::warn!` to top-level imports in app_state.rs and chat.rs
- [ ] **Step 3: Add missing `key` props to for loops (M29–M31)**
  - Add `key: "{op.id}"` to activity_modal.rs pending/dead-letter loops
  - Add `key: "{msg.id}"` to conversation_view.rs message loop
  - Add `key: "{contact.username}"` to chat_list.rs contact loop
- [ ] **Step 4: Fix remaining minor items (M24–M28, M33)**
  - Fix ZWJ skip loop edge case in pattern_extractor.rs
  - Add `.context("subkey N")` to try_join! arms in dht_sync.rs
  - Fix countdown double-read race in hooks.rs
  - Use `u32::try_from` with logging for qr.rs cast
  - Use `u32::try_from` with logging for totp.rs defaults
  - Replace `unwrap_or(u32::MAX)` with logged fallback in app_state.rs
- [ ] **Step 5: Verify compile/lint/build**
  - Run: `cargo check`
  - Run: `cargo clippy -- -D warnings`
  - Run: `dotenvx run -- ~/.cargo/bin/dx build --platform desktop`
- [ ] **Step 6: Commit**
  - `git commit -m "refactor: fix formatting, convention violations, missing key props, and minor edge cases"`

### Task 12: Final Verification and Release Readiness

**Files:**
- Modify: `docs/superpowers/reviews/2026-04-02-findings-closure.md`

- [ ] **Step 1: Run final verification suite**
  - Run: `cargo check`
  - Run: `cargo clippy -- -D warnings`
  - Run: `cargo test`
  - Run: `cargo check --target wasm32-unknown-unknown`
  - Run: `dotenvx run -- ~/.cargo/bin/dx build --platform web`
  - Run: `dotenvx run -- ~/.cargo/bin/dx build --platform desktop`
- [ ] **Step 2: Manual web camera cleanup verification (`I10`)**
  - Start scanner on web build, navigate/unmount overlay, verify camera stream fully stops.
- [ ] **Step 3: Confirm all IDs are closed with commit refs and verification notes**
- [ ] **Step 4: Final commit**
  - `git add docs/superpowers/reviews/2026-04-02-findings-closure.md`
  - `git commit -m "docs: finalize greenfield remediation closure report"`

---

## Execution Rules

- Do not batch unrelated fixes into one commit.
- Keep one active task in progress at a time.
- Prefer minimal safe changes first, then optimization refactors.
- If a finding is invalid after deeper inspection, keep the ID and mark it `Not Applicable` with evidence.
- No `#[allow(dead_code)]` additions.
- No panic paths (`unwrap`, `expect`, `unreachable!`) in runtime logic.
- Use `crate::helpers::spawn` by default; use `spawn_blocking` only for CPU-bound work.
- Do not use `tokio::spawn` for paths touching Dioxus `GlobalSignal`s.
- On `wasm32`, do not use `std::time::Instant` or `SystemTime::now()`; use `now_epoch_*` helpers.

---

## Exit Criteria

- All IDs (`C1..C9`, `I1..I22`, `O1..O10`, `S1..S26`, `M1..M33`) marked `Closed` in `docs/superpowers/reviews/2026-04-02-findings-closure.md`
- `cargo check`, `cargo clippy -- -D warnings`, and final builds pass
- Web and desktop builds succeed for touched areas
- No new dead-code allows and no silent non-fatal error swallowing where logging is required
- Route, sync, and camera cleanup behaviors manually verified and logged
