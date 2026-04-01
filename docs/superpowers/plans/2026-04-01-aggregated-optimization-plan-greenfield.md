# Aggregated Optimization Plan (Greenfield, Test-Light)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Aggregate and execute all discovered simplification and optimization work (including major backend and UI/RSX refactors) with safe sequencing, measurable outcomes, and no new test-file or helper-script authoring during current greenfield velocity.

**Architecture:** Run in six waves: baseline capture, correctness/data integrity, runtime/sync performance, RSX/view simplification, schema/API hardening, and observability/final verification. Each task is small, isolated, and independently revertable.

**Tech Stack:** Rust nightly, Dioxus, Veilid DHT/TableDB, Automerge/autosurgeon, recapn/Cap'n Proto, tokio, cargo check/clippy/build.

---

## Policy Override (User-Requested)

- Current project mode is greenfield/high-change; **do not create new test files right now**.
- Keep verification lightweight: prefer existing commands and manual smoke matrices; avoid creating new benchmark/check scripts for now.
- When the codebase stabilizes, convert this plan into a test-first hardening pass.

---

## Scope Decomposition

1. Baseline and instrumentation (must run first)
2. Correctness and data-integrity fixes
3. Sync/runtime performance optimizations
4. RSX/view simplification and render-cost reduction
5. Schema/model/API hardening and migration
6. Logging/operational hardening and final benchmark comparison

## Context-Mode Refresh Priority (2026-04-01)

Based on fresh context-mode + subagent audit, execute these first inside the waves below:

1. Prevent pending-op ID collisions across restarts (`src/models/pending_operation.rs`, `src/veilid/pending_ops.rs`).
2. Wire `read_at` + `read_up_to` receipts (`src/models/chat/message.rs`, `src/helpers/chat_hooks.rs`).
3. Remove `.ok().flatten()` silent fallback in sync reads (`src/helpers/sync/store_trait.rs`, `src/veilid/dht_sync.rs`).
4. Deduplicate sync-queue wake sleepers (`src/veilid/sync_queue.rs`).
5. Simplify highest-cost RSX files while preserving semantics (`activity_modal`, `post_register`, `pairing`, `nav_layout`).

Safe-immediate items from audit: pending-op ID seeding, sync wake dedupe, recompression metadata-only queue, sync-status API cleanup.

## File Structure Map

- Create: `src/veilid/change_dispatcher.rs`
- Create: `src/components/overlays/activity_timeline_row.rs`
- Create: `docs/superpowers/reports/2026-04-01-optimization-baseline.md`
- Create: `docs/superpowers/reports/2026-04-01-optimization-results.md`
- Modify: `src/models/chat/message.rs`
- Modify: `src/helpers/chat_hooks.rs`
- Modify: `src/components/features/chat/conversation_view.rs`
- Modify: `src/helpers/sync/store_trait.rs`
- Modify: `src/veilid/dht_sync.rs`
- Modify: `src/veilid/sync_queue.rs`
- Modify: `src/helpers/sync/sync_status.rs`
- Modify: `src/models/pending_operation.rs`
- Modify: `src/veilid/pending_ops.rs`
- Modify: `src/veilid/veilid_core.rs`
- Modify: `src/veilid/mod.rs`
- Modify: `src/veilid/dht_store.rs`
- Modify: `src/veilid/recompression_manager.rs`
- Modify: `src/veilid/training_queue.rs`
- Modify: `src/components/overlays/activity_modal.rs`
- Modify: `src/components/overlays/mod.rs`
- Modify: `src/components/overlays/post_register.rs`
- Modify: `src/components/features/chat/add_contact.rs`
- Modify: `src/components/auth/pairing.rs`
- Modify: `src/components/auth/login_signup.rs`
- Modify: `src/router/nav_layout.rs`
- Modify: `src/components/features/chat/chat_list.rs`
- Modify: `src/components/features/totp.rs`
- Modify: `src/models/app_state.rs`
- Modify: `src/schemas/app_state.capnp`
- Modify: `src/helpers/migration.rs`
- Modify: `src/models/sync.rs`
- Modify: `src/veilid/table_store.rs`
- Modify: `src/components/auth/pin_gate.rs`
- Modify: `src/veilid/dht_watcher.rs`
- Modify: `src/main.rs`

---

## Wave 0: Baseline and Instrumentation

### Task 0: Capture Lightweight Baseline Before Any Refactor

**Files:**
- Create: `docs/superpowers/reports/2026-04-01-optimization-baseline.md`

- [ ] **Step 1: Capture baseline using existing commands and manual timings**

Run: `cargo check --features desktop`
Run: `cargo clippy --features desktop`
Run: `dotenvx run -- ~/.cargo/bin/dx build --platform desktop`

Manual baseline capture:
1. Startup to first interactive screen (3 runs, median).
2. Sync queue drain behavior for representative pending ops.
3. DHT value-change burst behavior (qualitative + rough timings).

- [ ] **Step 3: Record medians/p95 and environment details**
- [ ] **Step 4: Commit**

```bash
git add docs/superpowers/reports/2026-04-01-optimization-baseline.md
git commit -m "docs(bench): capture pre-optimization baseline"
```

---

## Wave 1: Correctness and Data Integrity

### Task 1: Wire `read_at` Read Receipts End-to-End

**Files:**
- Modify: `src/models/chat/message.rs`
- Modify: `src/helpers/chat_hooks.rs`
- Modify: `src/components/features/chat/conversation_view.rs`

- [ ] **Step 1: Capture current behavior and failure evidence**
- Add temporary debug logs proving `Read` deserializes with zero timestamp.

- [ ] **Step 2: Implement minimal fix**
- Deserialize `chat_capnp::DeliveryState::Read` using `msg.read_at()`.
- Apply `read_up_to` to outgoing local messages and persist only on change.

- [ ] **Step 3: Verify**

Run: `cargo check --features desktop`
Run: `cargo clippy --features desktop`
Run: `dotenvx run -- ~/.cargo/bin/dx serve`

Manual pass criteria:
1. Open one conversation on two devices/sessions.
2. Read on receiver side.
3. Sender side transitions `Sending...` -> `Delivered` -> `Read` reliably.

- [ ] **Step 4: Commit**

```bash
git add src/models/chat/message.rs src/helpers/chat_hooks.rs src/components/features/chat/conversation_view.rs
git commit -m "fix(chat): preserve read_at and project read_up_to into message status"
```

---

### Task 2: Stop Swallowing DHT Read Errors During Reconcile

**Files:**
- Modify: `src/helpers/sync/store_trait.rs`
- Modify: `src/veilid/dht_sync.rs`

- [ ] **Step 1: Capture current `.ok().flatten()` callsites**
- [ ] **Step 2: Replace with explicit error-propagating matches**
- [ ] **Step 3: Verify**

Run: `cargo check --features desktop`
Run: `cargo clippy --features desktop`
Run: `dotenvx run -- ~/.cargo/bin/dx serve`

Manual pass criteria:
1. Trigger sync while network is flaky.
2. Observe errors are surfaced/logged, not silently treated as empty remote state.
3. No destructive overwrite behavior.

- [ ] **Step 4: Commit**

```bash
git add src/helpers/sync/store_trait.rs src/veilid/dht_sync.rs
git commit -m "fix(sync): propagate DHT read errors instead of collapsing to None"
```

---

### Task 3: Make `CreateIdentity` Retry-Safe and Idempotent

**Files:**
- Modify: `src/veilid/sync_queue.rs`
- Modify: `src/models/pending_operation.rs`
- Modify: `src/veilid/pending_ops.rs`

- [ ] **Step 1: Reproduce duplicate/orphan identity scenario once and log keys**
- [ ] **Step 2: Persist provisional record identity and reuse on retry**
- [ ] **Step 3: Verify**

Run: `cargo check --features desktop`
Run: `cargo clippy --features desktop`

Manual pass criteria:
1. Simulate failure after remote record creation and before local persist.
2. Retry operation.
3. Confirm only one DHT identity key is used.

- [ ] **Step 4: Commit**

```bash
git add src/veilid/sync_queue.rs src/models/pending_operation.rs src/veilid/pending_ops.rs
git commit -m "fix(sync): make create-identity retry path idempotent"
```

---

### Task 3b: Prevent Pending-Operation ID Collisions Across Restarts

**Files:**
- Modify: `src/models/pending_operation.rs`
- Modify: `src/veilid/pending_ops.rs`

- [ ] **Step 1: Seed ID counter from persisted max pending/dead-letter ID during index init**
- [ ] **Step 2: Keep key format backward-compatible**
- [ ] **Step 3: Verify**

Run: `cargo check --features desktop`
Run: `cargo clippy --features desktop`

Manual pass criteria:
1. Start app with existing pending ops, restart, enqueue new op.
2. New op ID is greater than historical max.
3. No overwrite/regression in pending/dead-letter list loading.

- [ ] **Step 4: Commit**

```bash
git add src/models/pending_operation.rs src/veilid/pending_ops.rs
git commit -m "fix(pending_ops): seed operation IDs from persisted max on startup"
```

---

## Wave 2: Sync and Runtime Performance

### Task 4: Deduplicate Scheduled Wake Timers in Sync Queue

**Files:**
- Modify: `src/veilid/sync_queue.rs`

- [ ] **Step 1: Instrument current timer-spawn count under backlog**
- [ ] **Step 2: Add single scheduled-wake state and rescheduling logic**
- [ ] **Step 3: Verify**

Run: `cargo check --features desktop`
Run: `cargo clippy --features desktop`

Manual pass criteria:
1. Enqueue many future ops.
2. Confirm one active wake timer behavior (instrumented logs).
3. Queue still drains correctly at scheduled times.

- [ ] **Step 4: Commit**

```bash
git add src/veilid/sync_queue.rs
git commit -m "perf(sync_queue): deduplicate delayed wake scheduling"
```

---

### Task 4b: Make Sync-Status Setter Semantics Explicit

**Files:**
- Modify: `src/helpers/sync/sync_status.rs`
- Modify: `src/veilid/sync_queue.rs`

- [ ] **Step 1: Remove or implement currently ignored `set_sync_in_progress` argument**
- [ ] **Step 2: Keep callsites behavior-equivalent**
- [ ] **Step 3: Verify**

Run: `cargo check --features desktop`
Run: `cargo clippy --features desktop`

Manual pass criteria:
1. Sync indicator transitions correctly idle <-> processing.
2. No redundant signal writes while idle.

- [ ] **Step 4: Commit**

```bash
git add src/helpers/sync/sync_status.rs src/veilid/sync_queue.rs
git commit -m "refactor(sync_status): make set_sync_in_progress semantics explicit"
```

---

### Task 5: Add Coalescing/Batched Dispatch for DHT Value Changes

**Files:**
- Create: `src/veilid/change_dispatcher.rs`
- Modify: `src/veilid/veilid_core.rs`
- Modify: `src/veilid/mod.rs`

- [ ] **Step 1: Instrument current one-spawn-per-event behavior**
- [ ] **Step 2: Implement keyed coalescing queue with bounded worker concurrency**
- [ ] **Step 3: Wire dispatcher into `VeilidUpdate::ValueChange` path**
- [ ] **Step 4: Verify**

Run: `cargo check --features desktop`
Run: `cargo clippy --features desktop`

Manual pass criteria:
1. Generate burst updates on same key and different keys.
2. Same-key bursts coalesce; different keys still process.
3. No processing starvation.

- [ ] **Step 5: Commit**

```bash
git add src/veilid/change_dispatcher.rs src/veilid/veilid_core.rs src/veilid/mod.rs
git commit -m "perf(dht): coalesce value-change dispatch with bounded workers"
```

---

### Task 6: Reduce Recompression Tracking Memory Footprint

**Files:**
- Modify: `src/veilid/dht_store.rs`
- Modify: `src/veilid/recompression_manager.rs`

- [ ] **Step 1: Replace queued payload blobs with version-only metadata**
- [ ] **Step 2: Keep old-version counters behavior-equivalent**
- [ ] **Step 3: Verify**

Run: `cargo check --features desktop`
Run: `cargo clippy --features desktop`

Manual pass criteria:
1. Recompression still triggers at threshold.
2. Migration progress/status remains correct.
3. Memory growth under read load is reduced.

- [ ] **Step 4: Commit**

```bash
git add src/veilid/dht_store.rs src/veilid/recompression_manager.rs
git commit -m "perf(recompression): track dictionary versions without storing payload blobs"
```

---

### Task 7: Optimize Training Queue Persistence and Dedupe

**Files:**
- Modify: `src/veilid/training_queue.rs`

- [ ] **Step 1: Reuse loaded raw docs instead of re-reading before serialize**
- [ ] **Step 2: Replace O(n^2) template dedupe with set-based merge**
- [ ] **Step 3: Verify**

Run: `cargo check --features desktop`
Run: `cargo clippy --features desktop`

Manual pass criteria:
1. Persist path behaves identically functionally.
2. No duplicate templates after repeated merges.
3. Training queue latency under heavy sample append is improved.

- [ ] **Step 4: Commit**

```bash
git add src/veilid/training_queue.rs
git commit -m "perf(training): remove duplicate loads and quadratic template dedupe"
```

---

### Task 7b: Make Pending-Op Dedup Replacement O(1)

**Files:**
- Modify: `src/veilid/pending_ops.rs`

- [ ] **Step 1: Add ID->dedup-key index for efficient replacement deletes**
- [ ] **Step 2: Update all mutation paths to keep index consistent**
- [ ] **Step 3: Verify**

Run: `cargo check --features desktop`
Run: `cargo clippy --features desktop`

Manual pass criteria:
1. Repeated enqueue of same dedup key replaces existing op.
2. Queue/dead-letter counts remain correct.
3. Enqueue latency is stable under larger queue size.

- [ ] **Step 4: Commit**

```bash
git add src/veilid/pending_ops.rs
git commit -m "perf(pending_ops): use O(1) dedup replacement index"
```

---

## Wave 3: RSX/View Simplification (DaisyUI Timeline Preserved)

### Task 8: Simplify `ActivityModal` Render Tree and Data Derivation

**Files:**
- Create: `src/components/overlays/activity_timeline_row.rs`
- Modify: `src/components/overlays/activity_modal.rs`
- Modify: `src/components/overlays/mod.rs`

- [ ] **Step 1: Extract row rendering and view-model helpers**
- Keep DaisyUI timeline classes (`timeline`, `timeline-middle`, `timeline-end`), no custom timeline replacement.

- [ ] **Step 2: Precompute display strings and status before RSX**
- [ ] **Step 3: Remove `unwrap()` usage in idle training text path**
- [ ] **Step 4: Verify**

Run: `cargo check --features desktop`
Run: `cargo clippy --features desktop`

Manual pass criteria:
1. Modal timeline visuals unchanged (DaisyUI timeline semantics retained).
2. Retry/dismiss actions still work.
3. Background and empty states render correctly.

- [ ] **Step 5: Commit**

```bash
git add src/components/overlays/activity_timeline_row.rs src/components/overlays/activity_modal.rs src/components/overlays/mod.rs
git commit -m "refactor(ui): simplify activity modal RSX while preserving DaisyUI timeline"
```

---

### Task 9: Decompose `PostRegister` into Focused Step Render Units

**Files:**
- Modify: `src/components/overlays/post_register.rs`

- [ ] **Step 1: Split large inline step blocks into helper render functions/components**
- [ ] **Step 2: Reduce repeated `draft.read()` calls by local snapshot where safe**
- [ ] **Step 3: Verify**

Run: `cargo check --features desktop`
Run: `cargo clippy --features desktop`

Manual pass criteria:
1. Terms -> DOB -> PIN -> Biometrics flow unchanged.
2. Continue button enablement unchanged.
3. Onboarding persist and route navigation unchanged.

- [ ] **Step 4: Commit**

```bash
git add src/components/overlays/post_register.rs
git commit -m "refactor(ui): simplify post-register RSX with step-level decomposition"
```

---

### Task 10: Simplify Auth/Contact Heavy RSX and Async Triggers

**Files:**
- Modify: `src/components/features/chat/add_contact.rs`
- Modify: `src/components/auth/pairing.rs`
- Modify: `src/components/auth/login_signup.rs`

- [ ] **Step 1: Add explicit single-flight guards for pairing generate/auto-pair**
- [ ] **Step 2: Add debounce + stale token logic for login auto-check**
- [ ] **Step 3: Reduce clone-heavy resource usage in Add Contact render path**
- [ ] **Step 4: Verify**

Run: `cargo check --features desktop`
Run: `cargo clippy --features desktop`
Run: `dotenvx run -- ~/.cargo/bin/dx serve`

Manual pass criteria:
1. No duplicate pairing generation on rapid input.
2. No overlapping auto-pair attempts.
3. Login status does not flicker under rapid typing.

- [ ] **Step 5: Commit**

```bash
git add src/components/features/chat/add_contact.rs src/components/auth/pairing.rs src/components/auth/login_signup.rs
git commit -m "perf(ui): simplify auth/contact render paths and stabilize async effects"
```

---

### Task 11: Remove Redundant Reactivity in Nav/Chat/TOTP

**Files:**
- Modify: `src/router/nav_layout.rs`
- Modify: `src/components/features/chat/chat_list.rs`
- Modify: `src/components/features/totp.rs`

- [ ] **Step 1: Merge duplicate route-restore effects into one deterministic path**
- [ ] **Step 2: Filter contacts without full collection clone**
- [ ] **Step 3: Replace runaway tick loop with lifecycle-safe tick mechanism**
- [ ] **Step 4: Verify**

Run: `cargo check --features desktop`
Run: `cargo clippy --features desktop`

Manual pass criteria:
1. Route restore executes once correctly after hydration.
2. Chat filter behavior unchanged.
3. TOTP countdown remains accurate without runaway task behavior.

- [ ] **Step 5: Commit**

```bash
git add src/router/nav_layout.rs src/components/features/chat/chat_list.rs src/components/features/totp.rs
git commit -m "refactor(ui): remove duplicate reactive work and unnecessary clones"
```

---

## Wave 4: Schema/Model/API Hardening

### Task 12: Align AppState Persistence Contract with Hydration Usage

**Files:**
- Modify: `src/models/app_state.rs`
- Modify: `src/schemas/app_state.capnp`
- Modify: `src/helpers/migration.rs`

- [ ] **Step 1: Migrate to store only needed fields (label order + route)**
- [ ] **Step 2: Keep backward compatibility with old payload shape**
- [ ] **Step 3: Verify**

Run: `cargo check --features desktop`
Run: `cargo clippy --features desktop`

Manual pass criteria:
1. Existing users keep nav order after upgrade.
2. New nav items still append deterministically.
3. Last active route restore still works.

- [ ] **Step 4: Commit**

```bash
git add src/models/app_state.rs src/schemas/app_state.capnp src/helpers/migration.rs
git commit -m "refactor(app_state): align persisted schema with actual hydration contract"
```

---

### Task 13: Harden Parsing Semantics (`FeatureId`, PendingOperation Version)

**Files:**
- Modify: `src/models/sync.rs`
- Modify: `src/models/pending_operation.rs`

- [ ] **Step 1: Replace lossy `FeatureId` defaulting with fallible parsing**
- [ ] **Step 2: Enforce explicit pending-op schema-version policy on read**
- [ ] **Step 3: Verify**

Run: `cargo check --features desktop`
Run: `cargo clippy --features desktop`

Manual pass criteria:
1. Unknown feature IDs are logged and rejected safely.
2. Unsupported pending-op versions fail predictably.

- [ ] **Step 4: Commit**

```bash
git add src/models/sync.rs src/models/pending_operation.rs
git commit -m "fix(models): make parsing fail-fast for unknown feature and op versions"
```

---

### Task 14: Consolidate Duplicate `table_store` API Paths

**Files:**
- Modify: `src/veilid/table_store.rs`

- [ ] **Step 1: Pick single canonical path (`Table` methods or free functions)**
- [ ] **Step 2: Delegate alternate path to canonical implementation**
- [ ] **Step 3: Verify**

Run: `cargo check --features desktop`
Run: `cargo clippy --features desktop`

Manual pass criteria:
1. Existing callers behave identically.
2. Compression/decompression behavior unchanged.

- [ ] **Step 4: Commit**

```bash
git add src/veilid/table_store.rs
git commit -m "refactor(table_store): consolidate duplicate APIs"
```

---

## Wave 5: Observability and Final Verification

### Task 15: Enforce Non-Fatal Logging Policy (`let _ =` cleanup)

**Files:**
- Modify: `src/components/auth/pin_gate.rs`
- Modify: `src/veilid/dht_watcher.rs`
- Modify: `src/main.rs`
- Modify: `src/veilid/recompression_manager.rs`

- [ ] **Step 1: Capture current `let _ =` occurrences in target paths**

Run: `rg -n "let _ =" src/components/auth/pin_gate.rs src/veilid/dht_watcher.rs src/main.rs src/veilid/recompression_manager.rs`

- [ ] **Step 2: Replace silent non-cleanup drops with logged handling**
- [ ] **Step 3: Verify**

Run: `rg -n "let _ =" src/components/auth/pin_gate.rs src/veilid/dht_watcher.rs src/main.rs src/veilid/recompression_manager.rs`
Run: `cargo check --features desktop`
Run: `cargo clippy --features desktop`

- [ ] **Step 4: Commit**

```bash
git add src/components/auth/pin_gate.rs src/veilid/dht_watcher.rs src/main.rs src/veilid/recompression_manager.rs
git commit -m "chore(logging): enforce explicit handling for non-fatal operations"
```

---

### Task 16: Final Benchmark Comparison and Smoke Matrix

**Files:**
- Create: `docs/superpowers/reports/2026-04-01-optimization-results.md`

- [ ] **Step 1: Re-run the same lightweight baseline scenarios after all waves**

Re-run the same three baseline scenarios captured in Task 0 and record comparable timing/behavior notes.

- [ ] **Step 2: Full project verification**

Run: `cargo check --features desktop`
Run: `cargo clippy --features desktop`
Run: `dotenvx run -- ~/.cargo/bin/dx build --platform desktop`

- [ ] **Step 3: Manual smoke matrix**

1. Login/signup with rapid typing
2. Pairing QR generate/join flow
3. Chat send/delivered/read transitions
4. Add contact via QR/paste
5. Route restore after restart
6. Sync queue drains to idle
7. Activity modal timeline + actions still correct

- [ ] **Step 4: Write results report with baseline deltas**
- [ ] **Step 5: Commit**

```bash
git add docs/superpowers/reports/2026-04-01-optimization-results.md
git commit -m "docs(bench): record optimization outcomes and regressions"
```

---

## Recommended Execution Order

1. Task 0
2. Tasks 3b, 1, 2, 3
3. Tasks 4, 4b, 5, 6, 7, 7b
4. Tasks 8-11
5. Tasks 12-14
6. Tasks 15-16

## Guardrails

- Keep changes minimal per task and commit frequently.
- For risky tasks (3, 5, 12), create a rollback checkpoint commit before modifications.
- Preserve DaisyUI timeline primitives; simplify render logic, not design-system structure.
- After stabilization milestone, run a dedicated test-authoring hardening plan.
