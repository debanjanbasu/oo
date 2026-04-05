# Codebase Review: Merged and Revalidated Simplification Opportunities

This document merges the earlier review with a second scan focused on file size,
function complexity, duplication, and allocation/discard patterns.

Validation date: 2026-04-05

---

## Priority 1 - Highest ROI (validated)

### 1. Unify nonce-prefixed AEAD helpers

**Files:** `src/veilid/store.rs`, `src/helpers/crypto/encryption.rs`

`wrap_conversation_key`/`unwrap_conversation_key` in
`src/helpers/crypto/encryption.rs` duplicate the nonce-prefix pattern already in
`src/veilid/store.rs` (`encrypt_with_nonce` + `decrypt`).

**Action:** Move shared nonce-prefix encrypt/decrypt helpers into
`helpers/crypto/encryption.rs` and reuse from both sides.

---

### 2. Remove handler registration boilerplate in sync init

**File:** `src/sync/init.rs` (17 `HandlerEntry` registrations, 17 `Box::pin(async move ...)`)

Identity handlers repeat a near-identical shape and obscure the actual business intent.

**Action:** Add a small helper macro (or equivalent helper constructor) for identity handler entries,
then rewrite `register_identity_handlers`, `register_child_handlers`, and `register_conv_handlers`.

---

### 3. Extract watch lifecycle helpers in conversation manager

**File:** `src/chat/manager.rs`

`watch_conversation` and `reestablish_watches` duplicate open/watch/error-close flow.
`unwatch_conversation` and `cancel_all_watches` duplicate cancel/close flow.

**Action:** Extract `open_and_watch` and `cancel_and_close` helpers to remove repetition
and reduce missed-close risk.

---

### 4. Split registration file from business logic

**File:** `src/sync/init.rs` (`reencrypt_subkeys`, `create_identity`)

Registration and business logic are mixed in a file intended for registry setup.

**Action:** Move `create_identity` to identity domain (for example `src/identity/record.rs`
or a dedicated identity service module) and move re-encryption logic to identity context/domain.

---

### 5. Break up large auth/scanner components

**Files:**
- `src/components/auth/pairing.rs` (377 LOC, complexity hotspot)
- `src/components/shared/qr_scanner_overlay.rs` (289 LOC, complexity hotspot)

Both components combine multiple concerns (state orchestration, async workflows,
validation, and rendering) and are the largest UI complexity points.

**Action:** Split into focused subcomponents/hooks:
- `Pairing`: share flow, pair flow, and validation/pair action hooks
- `QrScannerOverlay`: camera/session lifecycle, decode loop, and presentation layers

---

## Priority 2 - Medium value simplifications

### 6. Add shared modal helper for `eval("showModal")`

**File(s):** `src/components/settings/account.rs` (confirmed), likely others

Dialog opening/closing via raw `eval()` is repeated and brittle.

**Action:** Introduce `use_modal(id)` wrapper for show/close and consistent error handling.

---

### 7. Consolidate route persistence/read helpers

**Files:** `src/router/helpers.rs`, `src/router/nav_layout.rs`

`LAST_ACTIVE_ROUTE.peek().clone()` and persistence calls are repeated in restore/persist paths.

**Action:** Centralize route-state read/persist behavior in router helpers to keep nav layout lean.

---

### 8. Reduce model packing ceremony (keep scope tight)

**Files:** `src/models/totp.rs`, `src/chat/contact.rs`, `src/chat/conversation.rs`

Pack/unpack code has repeated outer structure.

**Action:** Prefer a small macro/helper for repeated list ceremony, not a deeply generic abstraction,
to avoid recapn type complexity.

---

### 9. Use canonical model serialization in sample generator

**File:** `src/bin/sample_generator.rs`

`serialize_*` helpers are disconnected from app serializers and can drift from schema.

**Action:** Reuse real pack/model serializers where possible for training samples.

---

## Priority 3 - Optional or low-impact optimizations

### 10. Dict blob tiny-payload fast path

**File:** `src/veilid/table_store.rs`

`store_dict`/`load_dict_opt` always go through async compression/decompression.
For very small payloads, spawn/compression overhead may dominate.

**Action:** Consider a small-size bypass threshold after measuring real payload distribution.

---

### 11. Targeted clone/allocation cleanup

**Hotspots by count:**
- `.clone(` concentrated in `src/identity/record.rs`, `src/chat/hooks.rs`, `src/components/auth/pairing.rs`
- `.to_string(` concentrated in `src/chat/record.rs`

**Action:** Replace avoidable ownership conversions with borrowed forms or `Arc<str>` where idiomatic.

---

### 12. `let _ =` audit in non-cleanup paths

**Top concentration:** `src/models/user/store.rs`, `src/helpers/platform/share.rs`

Some uses are valid fire-and-forget cleanup; some should log errors explicitly.

**Action:** Keep intentional cleanup discards, but convert non-cleanup discards to
`if let Err(e) = ... { warn!(...) }`.

---

## Revalidated findings from previous review

### Keep (validated)

- #1 AEAD helper unification
- #2 handler registration abstraction
- #3 watch lifecycle helper extraction
- #5 modal helper
- #6 pack/unpack simplification (with restrained scope)
- #10 dict tiny-payload optimization (measure first)
- #11 move `create_identity`/`reencrypt_subkeys` out of `sync/init.rs`
- #13 sample generator serializer alignment

### Adjust

- #4 `nav_layout` drag-state consolidation:
  current file does not use the exact state shape described; still a valid simplification target,
  but lower impact than initially suggested.

- #7 redundant API/context setup in manager:
  partially already handled (for example `cancel_all_watches` resolves context once).
  Keep as minor cleanup, not a major item.

- #12 blanket migration to `with_record`:
  not always correct for long-lived watches (`chat/manager.rs` intentionally keeps records open).
  Prefer lifecycle helper extraction over blanket `with_record` replacement.

### Drop

- #8 `PeerSignal::to_bytes` allocation issue:
  current implementation already uses `Vec::with_capacity` per variant in
  `src/chat/signal.rs`; no immediate simplification win.

- #9 `active_keys()` clone caching:
  likely low impact unless profiling shows hot-path pressure.

---

## Suggested execution order

1. `sync/init.rs` cleanup: handler abstraction + move business logic out
2. `chat/manager.rs` lifecycle helper extraction
3. AEAD nonce helper unification
4. `Pairing` component split
5. `QrScannerOverlay` split
6. modal helper + router helper dedup
7. serialization alignment (`sample_generator`) and selective pack/unpack cleanup
8. optional optimization pass (`table_store` tiny payload, clone/audit pass)

---

## Additional Pass (New opportunities in unexplored modules)

### A1. `pending_ops` dedup/index update flow is repeated and can be normalized

**File:** `src/sync/pending_ops.rs`

`enqueue`, `update_op`, `remove`, `move_to_dead_letter`, and `retry_from_dead_letter`
all manually juggle index + dedup transitions.

**Action:** Extract a small internal transition layer for:
- writing/removing rows
- pending index updates
- dedup updates

This reduces branch-heavy duplication and lowers regression risk in queue semantics.

---

### A2. `queue::process_queue` mixes selection, scheduling, and retry state machine

**File:** `src/sync/queue.rs`

`process_queue` currently handles readiness filtering, user prioritization,
operation dispatch, backoff, DLQ transitions, and wake scheduling in one method.

**Action:** Split into focused helpers:
- `collect_ready_ops`
- `prioritize_ops`
- `handle_failure`
- `handle_success`

No behavior change; improves readability and future retry-policy changes.

---

### A3. `compression::codec` has repeated domain/legacy fallback branching

**File:** `src/compression/codec.rs`

`compress` and `decompress` both branch on domain and legacy/versioned framing,
with repeated spawn/decompress patterns.

**Action:** Introduce internal helper functions for:
- framed header handling
- structured/plain domain decode paths
- fallback policy sequencing

This should reduce complexity in `decompress` and clarify old-data compatibility behavior.

---

### A4. Snapshot cleanup silently discards delete errors in multiple places

**File:** `src/helpers/sync/snapshots.rs`

`let _ = table_store::delete(...)` appears in retention/hard-cap cleanup loops.

**Action:** Replace with explicit warn logging for non-fatal delete failures;
keep flow non-blocking but observable.

---

### A5. Background stale-repack and compaction tasks discard errors silently

**File:** `src/helpers/sync/store_trait.rs`

`load_local` and `ensure_automerge_current` spawn background tasks with ignored errors.

**Action:** Wrap with explicit non-fatal logging (`warn!`) to preserve visibility
without changing control flow.

---

### A6. Sharing module duplicates blob/file preparation logic

**File:** `src/helpers/platform/share.rs`

`share_image_svg` and `share_image_with_text` both build SVG blobs/files and set
ShareData fields with similar steps.

**Action:** Extract wasm-only helpers:
- `svg_blob(svg)`
- `svg_file(blob, filename)`
- `share_data_with_files(...)`

This will reduce repeated JS interop boilerplate and improve correctness consistency.

---

### A7. `copy_to_clipboard` / `download_blob` contain intentional best-effort calls that should be documented centrally

**File:** `src/helpers/platform/share.rs`

Several `let _ =` calls are legitimate browser best-effort operations.

**Action:** Keep discards where appropriate, but centralize in small helpers with
single-point comments explaining intentional fire-and-forget semantics.

---

### A8. `training_queue` has repeated account-key derivation and column writes

**File:** `src/compression/training_queue.rs`

`persist_samples`, `get_last_training`, `reset_after_training`, and
`load_all_patterns` repeat key construction and table interactions.

**Action:** Introduce an internal `TrainingKeys` helper and small read/write wrappers
to remove repeated scoped-key setup and reduce accidental column/key mismatch.

---

### A9. `sample_collector` LRU implementation can be simplified with clear cost boundaries

**File:** `src/compression/samples.rs`

Current custom LRU is intentionally simple but carries O(n) reposition scans.

**Action:** Keep current behavior, but encapsulate LRU internals behind a smaller API
and document complexity assumptions; revisit data structure only if profiling warrants.

---

### A10. `models/user/auth.rs` has repeated login result mapping paths

**File:** `src/models/user/auth.rs`

`check_credentials`, `verify_password`, and `hydrate_remembered_user` each map
`try_login` results in slightly different but structurally similar ways.

**Action:** Add focused mapping helpers (for outcome and bool cases) to reduce repetition
and keep `try_login` semantics centralized.

---

### A11. `models/pending_operation.rs` leaks interned model IDs forever

**File:** `src/models/pending_operation.rs`

Dynamic `OpType::Model` IDs are interned via `Box::leak` and retained forever.

**Action:** Keep for now (small bounded ID set expected), but explicitly document
boundedness assumptions and enforce optional guardrails (for example, max distinct
dynamic IDs) to prevent accidental unbounded growth.

**Status (2026-04-05):** Implemented in `src/models/pending_operation.rs`.
Dynamic model IDs still intern via `Box::leak` to preserve wire/runtime behavior,
with an explicit soft guardrail (`MAX_DYNAMIC_MODEL_IDS_SOFT = 256`), one-time
warning telemetry, and `debug_assert!` for debug builds when cardinality exceeds
the expected bound.

---

### A12. `qr_scanner` has platform-shape duplication across scan/can-scan paths

**File:** `src/helpers/platform/qr_scanner.rs`

Platform branches duplicate plugin setup and result normalization for
`can_scan`, `scan_async`, and `scan_image_file_async`.

**Action:** Extract tiny platform adapter helpers for plugin init and result
normalization to reduce conditional duplication without changing behavior.

---

## New Ordered Backlog (after latest pass)

1. `src/sync/pending_ops.rs` transition helper extraction (A1)
2. `src/sync/queue.rs` process split into state-machine helpers (A2)
3. `src/helpers/sync/snapshots.rs` + `src/helpers/sync/store_trait.rs` non-fatal logging cleanup (A4, A5)
4. `src/helpers/platform/share.rs` wasm helper extraction (A6, A7)
5. `src/compression/codec.rs` decompression flow split/clarification (A3)
6. `src/compression/training_queue.rs` key/wrapper consolidation (A8)
7. `src/models/user/auth.rs` login-result mapping simplification (A10)
8. `src/helpers/platform/qr_scanner.rs` platform adapter cleanups (A12)
9. Optional/measurement-gated tasks: A9, A11

---

## Requested Cross-Cutting Review (5 lenses)

### 1) Files not yet analyzed in detail

Coverage snapshot for `src/compression/`, `src/models/`, `src/helpers/sync/`, `src/helpers/platform/`:
- Total files: 31
- Already represented in this doc: 11
- Not yet represented: 20

Highest-priority unmentioned files by size:
- `src/models/user/mod.rs` (310)
- `src/compression/trainer.rs` (232)
- `src/compression/recompression.rs` (204)
- `src/compression/patterns.rs` (189)
- `src/models/user/password.rs` (153)
- `src/models/user/pairing.rs` (134)
- `src/models/app_state.rs` (111)
- `src/helpers/platform/qr.rs` (83)
- `src/models/user/session_crypto.rs` (78)

New opportunities from this pass:

### B1. `User` module boundary cleanup (single-implementer abstraction + file size)

**File:** `src/models/user/mod.rs`

`Packable` currently has only one implementation (`User`) in this module, while the
module itself is large and already delegates to `auth`, `onboarding`, `pairing`, etc.

**Action:** Either (a) expand `Packable` usage to other models that already use pack/unpack,
or (b) remove/inline `Packable` and keep direct `User::pack/unpack` API to reduce abstraction overhead.

Effort: Medium

---

### B2. Split `new_device_login` orchestration into staged helpers

**File:** `src/models/user/pairing.rs`

`new_device_login` performs identity pull, keypair re-encryption, local persistence,
session setup, and a large spawned hydration pipeline in one function.

**Action:** Split into internal steps:
- `hydrate_identity_profile(...)`
- `build_local_user(...)`
- `post_pairing_hydration(...)`

**Status (2026-04-05):** Implemented in `src/models/user/pairing.rs`.
`new_device_login` now orchestrates staged helpers for identity hydration,
local `User` construction, and post-pairing background hydration while
preserving existing behavior and error semantics.

Effort: Medium

---

### B3. Training lifecycle guard for status transitions

**File:** `src/compression/trainer.rs`

`maybe_train` manually sets/clears `TRAINING_STATUS` around async work. This is correct
today but fragile if early returns/growth are introduced.

**Action:** Use a local RAII-style status guard to ensure status reset and timestamp updates
are always consistent.

Effort: Medium

---

### B4. Recompression cleanup observability and table-definition centralization

**File:** `src/compression/recompression.rs`

`cleanup_old_dictionaries` uses best-effort delete without logging; migration targets are
hardcoded inline in `recompress_table_store`.

**Action:**
- Add warn logging for non-fatal dictionary delete failures.
- Move table migration descriptors into a small static list/helper for readability and easier extension.

Effort: Quick win

---

### B5. Replace silent numeric fallback in QR rendering path

**File:** `src/helpers/platform/qr.rs`

`u32::try_from(qr_width).unwrap_or(0)` silently degrades to `0` width.

**Action:** Return a typed error instead of fallback-to-zero for conversion failure.

Effort: Quick win

---

### 2) Cross-cutting patterns (error handling, imports, type conversions)

Observed global counts:
- `.clone(`: 192
- `.to_string(`: 136
- `let _ =`: 70
- `if let Err(`: 65

Top concentration for `let _ =`:
- `src/models/user/store.rs` (10)
- `src/helpers/platform/share.rs` (9)
- `src/helpers/platform/qr_scanner.rs` (6)
- `src/helpers/sync/snapshots.rs` (3)
- `src/compression/training_queue.rs` (3)

New opportunities from this pass:

### B6. Normalize non-fatal error handling at discard hotspots

**Files:**
- `src/models/user/store.rs`
- `src/helpers/platform/share.rs`
- `src/helpers/platform/qr_scanner.rs`
- `src/helpers/sync/snapshots.rs`
- `src/compression/training_queue.rs`

**Action:** Keep intentional fire-and-forget where justified, but convert non-cleanup
discard paths to explicit warn-logged handling.

Effort: Quick win

---

### B7. Reduce allocation churn in hot path string/object conversions

**Hotspots:**
- `.to_string(` concentrated in chat/user sync flows (`src/chat/record.rs`, `src/chat/invite.rs`, `src/chat/conversation.rs`)
- `.clone(` concentrated in `src/identity/record.rs`, `src/chat/hooks.rs`, `src/components/auth/pairing.rs`

**Action:** Prefer borrowing or `Arc<str>` propagation when ownership transfer is not required.

Effort: Medium

---

### B8. Unify FFI boolean-string boundary parsing

**Files:**
- `src/helpers/crypto/biometric.rs`
- `src/helpers/platform/qr_scanner.rs`
- `src/helpers/platform/deep_link.rs`

All three follow similar plugin-init + string-response normalization patterns.

**Action:** Extract small platform-FFI helper utilities for boolean/string parsing,
reducing duplication and divergent behavior risk.

Effort: Medium

---

### 3) Structural redundancy

### B9. Consolidate repeated `persist_and_sync` wrappers

**Files:**
- `src/models/totp.rs`
- `src/chat/contact.rs`
- `src/chat/conversation.rs`
- `src/models/app_state.rs`

All wrap `save_and_enqueue::<Self>(ctx.storage_key(), ...)` with near-identical code.

**Action:** Add a small trait default helper for model persistence wrappers, or a shared
utility method shape to remove repeated boilerplate.

Effort: Quick win

---

### B10. Status signal modules use repeated patterns

**Files:**
- `src/helpers/sync/sync_status.rs`
- `src/helpers/sync/training_status.rs`
- `src/helpers/sync/upgrade_status.rs`

Each module defines state enum + global signal + set/clear/increment style functions.

**Action:** Keep separate domains, but extract a tiny shared pattern (macro/helper) for
common signal mutation idioms.

**Status (2026-04-05):** Implemented via shared mutation macros in
`src/helpers/sync/signal_mutation.rs` and adoption across:
- `src/helpers/sync/sync_status.rs`
- `src/helpers/sync/training_status.rs`
- `src/helpers/sync/upgrade_status.rs`

Effort: Medium

---

### 4) Unused or underused abstractions

### B11. Thin abstraction audit (keep/remove decisions)

Candidates:
- `src/sync/storage.rs` re-exports only `load_local` / `pull_and_merge`
- `src/helpers/sync/automerge.rs::reconcile_doc` is a direct wrapper over `reconcile_to_automerge`
- `Packable` currently has single implementer in `src/models/user/mod.rs`

**Action:** For each, decide explicitly: broaden adoption or remove indirection.

Effort: Quick win

---

### B12. Session-scoped spawn abstraction mismatch

Notes:
- Project docs reference `spawn_session_scoped`, but no symbol/callsite appears in `src/`.
- Session safety is currently enforced via `session::is_current(...)` and `SessionGuard` in selected places.

**Action:** Either re-introduce a concrete `spawn_session_scoped` helper and adopt it in
watcher/trainer-style loops, or remove stale references and standardize on existing guards.

Effort: Medium

---

### 5) Module coupling and dependency patterns

Coupling indicators from this pass:
- `models/user` shows highest fan-out among file prefixes in this review slice.
- `helpers` is highest fan-in target from multiple domains.

### B13. Reduce `models/user` fan-out by introducing tighter internal service boundaries

**Area:** `src/models/user/*`

`auth`, `password`, `pairing`, `sync`, and `store` cross-call each other and helpers heavily.

**Action:** Define explicit internal service layers (`crypto ops`, `session ops`, `store ops`)
and keep cross-submodule calls flowing through these boundaries.

**Status (2026-04-05):** Closed as governance-complete for this cycle.
`src/models/user/` structure and `AGENTS.md` now codify internal service boundaries
(`crypto ops`, `session/auth ops`, `store/sync ops`) as enforceable conventions.
Further work is optimization/future-hardening, not an open blocker.

Effort: Medium

---

### B14. Prevent `helpers` from becoming a catch-all dependency hub

**Area:** `src/helpers/*`

`helpers` is a central dependency target across chat/components/compression/models/sync.

**Action:**
- Keep `helpers` thin and purpose-focused.
- Move domain-specific helpers back into domain modules when coupling drifts.
- Prefer narrow re-export modules over broad utility grab-bags.

**Status (2026-04-05):** Implemented for this cycle.
- Governance rules are codified in `AGENTS.md` (`helpers/` boundary section).
- Catch-all re-exports were tightened by removing broad sync re-exports from
  `src/helpers/mod.rs` and migrating callsites to explicit module imports.

Effort: Medium

---

## Quick-Win vs Medium Effort labels (new items)

- Quick wins: B4, B5, B6, B9, B11
- Medium: B1, B2, B3, B7, B8, B10, B12, B13, B14

---

## Third Pass — Validated additions from deep review

### C1. `RecordKey::from_str` boilerplate (26 call sites)

**Files:** `chat/manager.rs`, `chat/hooks.rs`, `chat/record.rs`, `chat/watcher.rs`,
`chat/signal.rs`, `chat/chat_helpers.rs`, `identity/watcher.rs`, `identity/context.rs`,
`identity/models.rs`, `models/user/password.rs`, `sync/init.rs`, `components/auth/pairing.rs`,
`helpers/crypto/encryption.rs`

Every call site wraps `RecordKey::from_str(s)` with either
`let Ok(key) = ... else { return; }` or `.map_err(|e| anyhow!("...{e}"))`.
26 occurrences with identical error-handling ceremony.

**Action:** Add a `parse_record_key(s: &str) -> Result<RecordKey>` utility in
`veilid/core/` that wraps the conversion with a standard context message.
Callers reduce to `let key = parse_record_key(s)?;`.

Effort: Quick win

---

### C2. `reconcile_doc` is a dead wrapper — inline or remove

**File:** `src/helpers/sync/automerge.rs` L50–52

```rust
pub fn reconcile_doc<T: Reconcile>(existing: Option<&[u8]>, value: &T) -> Result<Vec<u8>> {
    reconcile_to_automerge(existing, value)
}
```

This is a 1:1 pass-through with zero added logic. It has callers in `store_trait.rs`.
This validates B11's "thin abstraction" finding.

**Action:** Replace all `reconcile_doc` call sites with `reconcile_to_automerge`
and delete `reconcile_doc`. Zero behavior change.

Effort: Quick win

---

### C3. `sync/storage.rs` is a 1-line re-export — inline or remove

**File:** `src/sync/storage.rs` (3 lines total)

```rust
pub use crate::helpers::sync::store_trait::{load_local, pull_and_merge};
```

This adds a layer of indirection that obscures where the real code lives.
Callers (e.g., `identity/watcher.rs`) import from `sync::storage` when they
could import directly from `helpers::sync::store_trait`.

**Action:** Inline the re-exports at each call site and remove `sync/storage.rs`.
Or, if the intent is to provide a stable public API, document that intent.

Effort: Quick win

---

### C4. Watcher dispatch — identity and chat watchers share session guard + pull-merge ceremony

**Files:** `src/identity/watcher.rs`, `src/chat/watcher.rs`

Both watchers follow the same pattern:
1. Capture session epoch / `SessionGuard`
2. Check if session is still current after async DHT pull
3. Acquire store lock → load local → merge remote → save
4. Update `CONVERSATION_META` / `USER` signal

The lock→load→merge→save pipeline is manually implemented in `merge_remote_page`
(chat) and `update_local_user` (identity). The `pull_and_merge` generic in
`store_trait.rs` already handles this for `CrdtModel` types but chat's
`MessagePage` merge has custom dedup logic that prevents direct reuse.

**Action:** Extract a `merge_under_lock<T>(key, remote, merge_fn)` helper that
handles the lock→load→save ceremony, taking a closure for the domain-specific
merge logic. This removes ~15 lines from each watcher.

Effort: Medium

---

### C5. `local_store.rs` duplicates dual-format column constants from `store_trait.rs`

**Files:** `src/chat/local_store.rs` L32–39, `src/helpers/sync/store_trait.rs` L26–32

Both define identical constants:
```rust
const COL_SNAPSHOT: u32 = 0;
const COL_AUTOMERGE: u32 = 1;
```

**Action:** Export these from `store_trait.rs` and import in `local_store.rs`.

Effort: Quick win

---

### C6. Global state scatter — 30+ statics across 15+ files

The codebase has 30+ `static` declarations (`OnceLock`, `LazyLock`, `AtomicBool`,
`AtomicU64`, `Mutex`, `RwLock`, `GlobalSignal`) scattered across 15+ files.
While each is locally justified, discoverability and lifecycle management suffer.

Key clusters:
- **App signals** (7): `main.rs` — `USER`, `PENDING_USER`, `NAV_BAR_ITEMS`,
  `LAST_ACTIVE_ROUTE`, `THEME`, `NETWORK_STATUS`, `CONVERSATION_META`
- **Sync state** (5): `queue.rs`, `pending_ops.rs`, `session.rs`
- **Veilid caches** (4): `api.rs`, `updates.rs`, `store.rs`, `change_dispatcher.rs`
- **Signal route state** (2): `signal.rs` — `LOCAL_ROUTE`, `ROUTE_CACHE`
- **Compression** (2): `codec.rs`, `samples.rs`
- **Crypto** (3): `encryption.rs` — `APP_PEPPER`, `CRYPTO_API`, `CRYPTO`
- **Registry** (3): `handler.rs`, `migration.rs`, `store_lock.rs`

**Action:** Not a refactor target right now — but add a "Global State Index"
section to README.md or a dedicated `docs/globals.md` listing all statics with
their module, type, and lifecycle (init-once vs mutable vs signal). This is a
documentation/discoverability improvement, not a code change.

Effort: Quick win (doc only)

---

### C7. `queue.rs::process_queue` — inline retry policy constants

**File:** `src/sync/queue.rs` L137–161

Retry parameters are hardcoded inline:
- `2u64.pow(op.attempts.min(10)) * 1000` — exponential backoff
- `.min(3_600_000)` — 1hr max delay
- `pending_ops::MAX_RETRIES` — referenced from another module

**Action:** Extract named constants (`BACKOFF_BASE_MS`, `MAX_BACKOFF_MS`) next
to `MAX_RETRIES` in `pending_ops.rs` for readability and single-point tuning.

Effort: Quick win

---

### C8. `chat/hooks.rs` — `use_chat_store` hook mixes too many concerns

**File:** `src/chat/hooks.rs` (379 LOC)

This single hook manages: message list state, typing indicators, send lifecycle,
peer key caching, group-aware signaling, watch/unwatch lifecycle, and conversation
metadata updates. It's the second-largest non-record file in the chat domain.

**Action:** Split into focused hooks:
- `use_messages(conv_key)` — message list + send
- `use_typing(conv_key)` — typing indicator state
- `use_conv_watch(conv_key)` — watch/unwatch lifecycle

This mirrors the component split pattern already suggested for `pairing.rs` (item 5).

**Status (2026-04-05):** Partially implemented in `src/chat/hooks.rs`.
Internal decomposition now exists along the planned axes while keeping the external API stable:
- `use_message_flow(...)` (message load/reload, peer-key cache, send lifecycle)
- `use_watch_lifecycle(...)` (watch/unwatch + cleanup)
- `use_typing_state(...)` and `use_send_typing(...)` (typing state + typing signal)

**Remaining:** optional follow-up extraction into fully separate internal hooks/modules
(`use_messages`, `use_typing`, `use_conv_watch`) if we want stricter file/module
boundaries; current pass intentionally avoids broader signature and module churn.

Effort: Medium

---

### C9. `pending_ops.rs` — dedup index operations repeat lock → load → mutate → save

**File:** `src/sync/pending_ops.rs` (385 LOC, validates A1)

`enqueue`, `update_op`, `remove`, `move_to_dead_letter`, and `retry_from_dead_letter`
all manually manage the same `INSTANCE` lock → read index → mutate → persist cycle.
The dedup map updates are also scattered across these functions.

Confirmed: A1 is valid but can be scoped more tightly. The core duplication is
the "transactional update" pattern — lock → load op list → apply mutation → flush.

**Action:** Extract `with_ops_mut(|ops| { ... })` helper that handles locking,
loading, and flushing. Each operation becomes a closure over the mutation.

Effort: Medium

---

## Validation Summary of Previous Items

| Item | Verdict | Notes |
|------|---------|-------|
| 1 (AEAD) | ✅ Confirmed | `wrap_conversation_key` duplicates `encrypt_with_nonce` exactly |
| 2 (handler macro) | ✅ Confirmed | 17 identical `HandlerEntry` shapes |
| 3 (watch helpers) | ✅ Confirmed | 4 functions share open/watch/close ceremony |
| 4 (split init.rs) | ✅ Confirmed | `create_identity` + `reencrypt_subkeys` = 100 LOC of business logic in registration file |
| 5 (split pairing) | ✅ Confirmed | 377 LOC, multi-concern component |
| 6 (modal helper) | ✅ Confirmed | `eval("showModal")` pattern found |
| 7 (route helpers) | ⚠️ Low impact | Already fairly centralized |
| 8 (pack ceremony) | ✅ Confirmed | Repeated outer ceremony, but inner recapn types make deep generics awkward |
| 9 (sample gen) | ✅ Confirmed | Disconnected serializers |
| 10 (dict fast path) | ⚠️ Measure first | Real payloads may already be large enough |
| 11 (clone audit) | ✅ Confirmed | `.clone(` = 192, `.to_string(` = 136 across codebase |
| 12 (`let _ =` audit) | ✅ Confirmed | 70 occurrences, top 5 files identified |
| A1 (pending_ops) | ✅ Confirmed → C9 | Scoped to `with_ops_mut` helper |
| A2 (queue split) | ⚠️ Defer | `process_queue` is 75 lines — complexity is manageable |
| A3 (codec branching) | ✅ Confirmed | `compress`/`decompress` have 3-way domain branch + legacy fallback |
| B1 (Packable) | ✅ Confirmed | Single implementer — inline or expand |
| B2 (pairing split) | ✅ Confirmed | `new_device_login` is an orchestration function |
| B3 (trainer guard) | ✅ Confirmed | Manual status set/clear on L99/L106 |
| B4 (recomp logging) | ✅ Quick win | |
| B5 (QR zero fallback) | ✅ Quick win | |
| B6 (discard audit) | ✅ Quick win | |
| B7 (alloc churn) | ✅ Confirmed | |
| B8 (FFI parsing) | ⚠️ Low impact | Only 3 files, patterns differ enough |
| B9 (persist_and_sync) | ✅ Confirmed | 4 identical wrappers over `save_and_enqueue` |
| B10 (status signals) | ⚠️ Defer | 3 modules, each is small — macro may add more complexity than it saves |
| B11 (thin abstractions) | ✅ Confirmed → C2, C3 | `reconcile_doc` and `sync/storage.rs` are trivially removable |
| B12 (session scoped) | ✅ Confirmed | `spawn_session_scoped` is documented but not implemented |
| B13 (user fan-out) | ⚠️ Defer | Architectural — needs design discussion |
| B14 (helpers hub) | ⚠️ Defer | Organizational — low urgency |

## Updated Execution Order

### Phase 1 — Quick wins (no behavior change)
1. C2: Remove `reconcile_doc` wrapper
2. C3: Inline `sync/storage.rs` re-exports
3. C5: Unify dual-format column constants
4. C7: Extract retry policy constants
5. B5: Fix QR zero-fallback
6. B4: Add recompression cleanup logging
7. C1: `parse_record_key` utility (26 sites)

### Phase 2 — High-impact abstractions
8. Item 1: AEAD helper unification
9. Item 2: Handler registration macro
10. Item 3: Watch lifecycle helpers (`open_and_watch`, `cancel_and_close`)
11. Item 4: Move business logic out of `sync/init.rs`
12. B9: `persist_and_sync` trait default
13. C9: `with_ops_mut` helper for `pending_ops.rs`

### Phase 3 — Component/hook splits
14. Item 5: Split `pairing.rs`
15. C8: Split `use_chat_store` hook
16. Item 6: `use_modal` helper
17. C4: Watcher merge helper

### Phase 4 — Optional / measure-first
18. B12: Implement or remove `spawn_session_scoped`
19. B1: `Packable` trait decision
20. Item 11: Clone/to_string audit
21. Item 12: `let _ =` → `warn!` audit
22. C6: Global state index doc

---

## Error Visibility Plan (user-facing, not just logs)

Goal: make failures visible to users when actionability exists, while preserving
inline validation UX and ErrorBoundary behavior for unexpected failures.

### E1. Define and enforce an error-surfacing policy matrix

**Scope:** app-wide

Policy matrix (canonical):

| Failure class | Typical examples | Surface to user | Engineering handling |
|---|---|---|---|
| Expected inline errors (predictable user-interaction failures) | Wrong password/PIN, invalid QR payload, malformed input, missing required field | Inline near active input/control (`text-error`) | Local `use_signal` error message; keep user-safe wording |
| Unexpected foreground failures | Unexpected action-handler/storage/decode failures during active UI flow | Nearest `ErrorBoundary` fallback | Bubble with `?` / `throw_error`; avoid warn-only silent return |
| Detached/background non-fatal failures | Queue/watch/trainer/recompression failures where primary flow continues | Activity UI via `BACKGROUND_ERRORS` (Activity modal/bar) | Route through `report_nonfatal(...)` / `spawn_report(...)` |
| Logging-only cleanup/fire-and-forget | True cleanup or platform best-effort operations with no user action available | No dedicated UX surface required | Keep logs; `let _ =` allowed only in this narrow class |

**Action:** keep this matrix mirrored in `README.md` and aligned with `AGENTS.md` coding rules.

Effort: Quick win

---

### E2. Fix warn-only authentication/PIN failure paths to be user-visible

**File:** `src/components/auth/pin_gate.rs`

`verify_pin_hash` internal failure currently logs (`warn!`) and returns silently,
leaving users without actionable feedback.

**Action:** add a dedicated UI error state for internal PIN verification failures,
display it inline, and keep lockout/wipe logic unchanged.

Effort: Quick win

---

### E3. Stop swallowing queue fetch failures in Activity modal

**File:** `src/components/overlays/activity_modal.rs`

Queue/dead-letter loads use `unwrap_or_default()`, hiding failures from the user.

**Action:** preserve existing data display, but add a visible fetch-error state
when pending/DLQ reads fail.

Effort: Quick win

---

### E4. Introduce a global background error signal and small UI surface

**Scope/files:**
- New signal module under `src/helpers/sync/` or `src/helpers/`
- Overlay integration in `src/components/overlays/`

`ErrorBoundary` does not catch detached spawned task failures by default.

**Action:** create a minimal `BackgroundError` signal/store with timestamp + domain +
message, and render it in existing activity/error overlay surfaces.

Effort: Medium

---

### E5. Replace silent background task drops with report helpers

**Files (high-priority):**
- `src/helpers/sync/store_trait.rs`
- `src/helpers/sync/snapshots.rs`
- `src/models/user/store.rs`
- `src/compression/recompression.rs`

Many background delete/store tasks currently do `let _ = ...` with no visibility.

**Action:** replace with `if let Err(e)` and route to both log + background error signal
when user-impacting.

Effort: Quick win

---

### E6. Standardize spawn error handling with helpers

**Scope:** async task callsites

**Action:** add helper wrappers such as:
- `spawn_report("context", async { ... })`
- `report_nonfatal("context", e)`

This avoids repetitive one-off warn patterns and makes user-visible routing consistent.

Effort: Medium

**Pass note (2026-04-05):** completed a targeted E5/E6 follow-up on remaining
user-impacting background warn-only paths in detached async infrastructure:

- `src/identity/sync_ops.rs`: create-identity background persistence failures now
  also route through `report_nonfatal("identity.sync_ops", ...)` while preserving
  existing control flow and return semantics.
- `src/veilid/core/updates.rs`: update-channel overflow drops now also route
  through `report_nonfatal("veilid.core.updates", ...)` (warn log retained).
- No foreground validation UX or inline user-input error behavior changed.

Remaining likely E5/E6 candidates to review later: `src/chat/hooks.rs`
warn-only send-path guards (intentional UX guardrails today), plus selective
best-effort cleanup warns in watch lifecycle helpers where additional reporting
may be too noisy.

---

### E7. Use user-safe error messages with `anyhow::Context` layering

**Scope:** foreground action handlers

`anyhow` is valuable for context chaining, but raw internal strings are often not ideal
for user display.

**Action:** split messages into:
- user-facing summary (`Could not load pending operations`)
- debug context in chain/logs (`table open failed: ...`)

Effort: Medium

---

### E8. ErrorBoundary usage audit for component-level operations

**Files (starting points):**
- `src/components/auth/login_signup.rs`
- `src/components/auth/pairing.rs`
- `src/components/features/totp.rs`
- `src/components/features/chat/add_contact.rs`

**Action:** for unexpected failures in foreground workflows, prefer boundary bubbling
over silent logging; keep predictable validation failures inline.

Effort: Medium

---

## Priority insertion into backlog

Add before current backlog item #1:

1. E2 + E3 (user-visible auth/activity errors)
2. E5 (replace silent discard paths with visible reporting where user-impacting)
3. E4/E6 (background error signal + spawn/report helpers)

Then continue with A/B backlog.

---

## Maximum Parallel Execution Plan

This section supersedes the purely sequential order above.

### Dependency gates
- **Gate G0 (serial):** E1 policy + E4/E6 reporting infrastructure.
- **Gate G1:** after G0, run all P1 lanes in parallel.
- **Gate G2:** after P1 merges, run P2 lanes in parallel.
- **Gate G3:** run broad codemods/sweeps last to minimize conflicts.

### P1 parallel lanes (high confidence, low overlap)
- **Lane P1-A (Auth UX):** E2 (`src/components/auth/pin_gate.rs`).
- **Lane P1-B (Activity UX):** E3 (+ E4 overlay wiring in `src/components/overlays/*`).
- **Lane P1-C (Sync helpers core):** C2, C3, C5, E5 for `src/helpers/sync/*`, `src/sync/storage.rs`, `src/chat/local_store.rs`.
- **Lane P1-D (Storage/compression observability):** B4, B5, E5 for `src/models/user/store.rs`, `src/compression/recompression.rs`, `src/helpers/platform/qr.rs`.
- **Lane P1-E (Queue internals):** C9 + C7 in `src/sync/pending_ops.rs`, `src/sync/queue.rs`.
- **Lane P1-F (Sync init refactor):** Item 2 + Item 4 in `src/sync/init.rs` + extracted identity modules.

### P2 parallel lanes (architectural)
- **Lane P2-A (Crypto/store):** Item 1 AEAD helper unification (`src/helpers/crypto/encryption.rs`, `src/veilid/store.rs`).
- **Lane P2-B (Chat infra):** Item 3 + C4 + C8 (`src/chat/manager.rs`, `src/chat/watcher.rs`, `src/identity/watcher.rs`, `src/chat/hooks.rs`).
- **Lane P2-C (UI decomposition):** Item 5 + Item 6 (`src/components/auth/pairing.rs`, shared modal helper, consumers).
- **Lane P2-D (Model wrapper cleanup):** B9 (`persist_and_sync` wrappers).

### P3 parallel lanes (broad/low urgency)
- **Lane P3-A (Wide codemod):** C1 `parse_record_key` across 26 call sites (run after P2 to avoid merge churn).
- **Lane P3-B (Docs/discoverability):** C6 global state index docs.
- **Lane P3-C (Policy consistency):** E7 + E8 foreground error messaging + ErrorBoundary audit.

### P4 optional / measure-first
- B12, B1, Item 11, Item 12.

### Merge-conflict rules for maximum throughput
- One lane owns one file-family at a time (`helpers/sync/*`, `sync/*`, `chat/*`, `components/auth/*`, etc.).
- Use one worktree per lane; rebase daily to `main`.
- Broad codemods (`C1`, Item 11/12) only after targeted refactors are merged.

---

## Full-Execution Parallelization (Execute all findings)

This section maps **all 55 findings** into a dependency-safe execution graph so
multiple agents can work concurrently with minimal merge conflicts.

### Workstream Groups

- **WG-ERR (Error visibility):** E1-E8
- **WG-SYNC (Sync/pipeline internals):** 2, 4, A1, A2, C2, C3, C5, C7, C9
- **WG-CHAT (Chat/watch/hooks):** 3, C4, C8
- **WG-UI (Component UX decomposition):** 5, 6, E2, E3
- **WG-CRYPTO-STORE:** 1, C1
- **WG-COMP (Compression):** 10, A3, A8, A9, B3, B4
- **WG-MODEL (Models/user abstractions):** 8, 9, A10, B1, B2, B9, B11, B12, C3
- **WG-CLEANUP (cross-cutting codemods/docs):** 7, 11, 12, B5, B6, B7, B8, B10, B13, B14, C6

### Critical Dependencies

- **D1:** E4/E6 (background reporting infrastructure) before E5 broad rollout.
- **D2:** C3 decision (keep/remove `sync/storage.rs`) before broad callsite updates.
- **D3:** Item 1 AEAD helper unification before large clone/error codemods in store/crypto.
- **D4:** Item 2 + Item 4 (`sync/init.rs`) before C9 pending/sync queue abstraction hardening.
- **D5:** Item 5/6 component splits before broad E8 boundary audit in those files.

### Parallel Waves

#### Wave 0 (serial foundation)
- E1 policy matrix + docs
- E4 background error signal
- E6 spawn/report helper utilities

#### Wave 1 (parallel low-overlap, high ROI)
- Lane W1-A: E2 (`pin_gate` user-visible internal failures)
- Lane W1-B: E3 (`activity_modal` load failures visible)
- Lane W1-C: C2 (`reconcile_doc` removal)
- Lane W1-D: C5 (shared dual-format constants)
- Lane W1-E: C7 (retry policy constants in queue)
- Lane W1-F: B5 (`qr.rs` silent fallback fix)
- Lane W1-G: B4 (recompression cleanup logging)
- Lane W1-H: C1 `parse_record_key` utility creation (no mass migration yet)

#### Wave 2 (parallel structural refactors)
- Lane W2-A: Item 2 + Item 4 (`sync/init.rs` macro + business logic extraction)
- Lane W2-B: Item 3 (`chat/manager.rs` lifecycle helpers)
- Lane W2-C: Item 1 (AEAD helper unification)
- Lane W2-D: A8 (`training_queue` key/wrapper consolidation)
- Lane W2-E: A10 (`models/user/auth.rs` login-result mapping)
- Lane W2-F: B9 (`persist_and_sync` wrapper consolidation)

#### Wave 3 (parallel decomposition)
- Lane W3-A: Item 5 (`pairing.rs` split)
- Lane W3-B: Item 6 (`use_modal` helper + callsites)
- Lane W3-C: C8 (`use_chat_store` split)
- Lane W3-D: C4 (watcher merge-under-lock helper)
- Lane W3-E: B2 (`new_device_login` staged split)

#### Wave 4 (full-scope sweeps)
- Lane W4-A: E5 apply report helpers across user-impacting background paths
- Lane W4-B: E7 user-safe error message layering (`anyhow::Context` + UI message split)
- Lane W4-C: E8 ErrorBoundary/throw_error audit in foreground components
- Lane W4-D: C3 finalization (if removing `sync/storage.rs`, migrate all imports)
- Lane W4-E: A1/C9 pending_ops transactional helper rollout

#### Wave 5 (optimization + governance + optional)
- Lane W5-A: A3 + 10 (`codec` branch cleanup + dict tiny-payload benchmark/decision)
- Lane W5-B: A6/A7 + A12 + B8 (platform share/scanner FFI helper consolidation)
- Lane W5-C: A9 (LRU simplification guardrails after measurement)
- Lane W5-D: A11 (`OpType::Model` interning guardrails)
- Lane W5-E: 11/12/B6/B7 clone/to_string/let-discard audit (codemod lane)
- Lane W5-F: C6/B13/B14 docs + architecture guidance on globals and helper boundaries
- Lane W5-G: B10/B12 decisions (status-signal macro and session-scoped spawn strategy)

### File Ownership Matrix (conflict control)

- `src/sync/*` -> WG-SYNC only (except E4/E6 utility hooks)
- `src/chat/*` -> WG-CHAT only
- `src/components/auth/*` + `src/components/overlays/*` -> WG-UI + WG-ERR only
- `src/helpers/sync/*` -> WG-SYNC + WG-ERR coordination required
- `src/helpers/platform/*` -> WG-CLEANUP/WG-UI only
- `src/compression/*` -> WG-COMP only
- `src/models/user/*` + `src/models/*` -> WG-MODEL only
- `src/veilid/*` + `src/helpers/crypto/*` -> WG-CRYPTO-STORE only

### Execution Rule: “all findings” requirement

No finding is dropped. Each item must end in one of:
- **Implemented** (code/doc change merged), or
- **Measured + accepted as no-change** (for measure-first items), with evidence link.

### Tracking table (all findings)

| Finding Set | Count | Primary Wave | Owner Group |
|-------------|-------|--------------|-------------|
| Priority Items (1-12) | 12 | W1-W5 | Mixed |
| A-items (A1-A12) | 12 | W2-W5 | Sync/Comp/Model/Cleanup |
| B-items (B1-B14) | 14 | W1-W5 | Model/Comp/Cleanup |
| C-items (C1-C9) | 9 | W1-W4 | Sync/Chat/Cleanup |
| E-items (E1-E8) | 8 | W0-W4 | Error/UI |

Total findings: **55**

---

## Legacy Track (L-items) — Execute all legacy/fallback/migration findings

These items formalize legacy-related work so it is tracked and executed with the
same rigor as A/B/C/E items.

### L1. Compression legacy fallback retirement criteria

**Files:** `src/compression/codec.rs`, `src/compression/recompression.rs`

Current behavior includes legacy/version fallback decode paths and old-version
migration logic.

**Action:**
- Define explicit criteria for removing legacy decode fallbacks.
- Instrument/measure remaining legacy payload incidence.
- Keep fallback path until incidence is below agreed threshold, then remove.

**Retirement criteria (all required):**
1. **Zero-use release window:** no legacy decode fallback hits for **28 consecutive days** on active devices.
2. **Device coverage floor:** telemetry/evidence covers at least one full sync cycle for each supported platform class (web + native).
3. **Migration completion check:** recompression pass reports no remaining old-version payloads in the measured sample set.
4. **Stability check after feature-freeze:** no new fallback hits during the final pre-removal release candidate window.
5. **Docs/ops closure:** README/AGENTS/review-opportunities references to "legacy compression fallback active" are updated in the same PR that removes code.

**Evidence collection process:**
1. Add/confirm a dedicated fallback marker (counter or structured log), e.g. `compression_legacy_fallback_hit domain=<structured|plain> version=<n>`.
2. During each release window, collect:
   - total decode attempts
   - fallback-hit count
   - hit rate (`fallback_hits / decode_attempts`)
   - last-seen timestamp per fallback version
3. Record weekly snapshots in this file (or linked release note) under an **L1 evidence log** table.
4. Before removal PR, attach a short evidence bundle:
   - observation window dates
   - per-platform counts
   - "last hit" timestamps
   - explicit statement that all criteria above passed
5. If any fallback hit reappears, reset the 28-day window and keep fallback logic unchanged.

**L1 evidence log template:**

| Window (UTC) | Platform | Decode attempts | Fallback hits | Hit rate | Last fallback hit | Notes |
|---|---|---:|---:|---:|---|---|
| YYYY-MM-DD..YYYY-MM-DD | web/native | 0 | 0 | 0.00% | none | |

Effort: Medium (measure-first)

---

### L2. Legacy table cleanup completion gate

**File:** `src/models/user/store.rs`

Legacy tables (`oo_chat_contacts`, `oo_chat_conv_idx`) are still cleaned during
delete flow.

**Action:**
- Add migration-complete criteria for removing legacy table cleanup code.
- Keep cleanup until all active versions are guaranteed migrated.

**Completion gate (explicit):**
- Keep `oo_chat_contacts` + `oo_chat_conv_idx` cleanup in `src/models/user/store.rs` while any supported app version can still create/read those tables.
- Removal is allowed only when all conditions hold:
  1. Legacy readers/writers are removed from supported release lines.
  2. A full support-window has elapsed (at least one complete forced-upgrade window for active devices).
  3. No legacy-table warnings are observed during delete flows in the observation window.
  4. README/AGENTS/docs are updated in the same PR to mark legacy table cleanup as retired.
- If any condition fails, keep cleanup path and re-check next release.

**Execution playbook:**
1. Add a temporary release note entry: "legacy table cleanup retirement candidate".
2. Observe logs/activity for legacy-table delete warnings through one release window.
3. If clean, remove cleanup branch in `src/models/user/store.rs` and update docs in the same change.
4. If not clean, keep code and document blockers in this file.

Effort: Quick win (planning + guardrail), Medium (removal)

---

### L3. Legacy parser compatibility audit (chat links/payloads)

**File:** `src/chat/chat_helpers.rs`

Legacy chat-link parsing and backward-compatible payload variants are accepted.

**Supported legacy formats (current):**
- `oo://chat?user={username}&dht={dht_key}` (legacy query-param link)
- `oo://chat/?data={base64url_no_pad(username|dht_key[|legacy_expiry])}` (legacy slash variant)
- `username|dht_key|legacy_expiry` (legacy optional third pipe-delimited field)

**Telemetry/log markers (lightweight):**
- `chat_parser_legacy_format format=legacy_query_params`
- `chat_parser_legacy_format format=legacy_data_slash_variant`
- `chat_parser_legacy_format format=legacy_optional_third_field`

**Action:**
- Enumerate supported legacy formats.
- Add deprecation timeline + telemetry/log markers for legacy format use.
- Remove parsing branches only after no-use window is observed.

Effort: Medium

---

### L4. Automerge dual-format migration closure

**Files:**
- `src/helpers/sync/store_trait.rs`
- `src/chat/local_store.rs`

Snapshot-first with automerge fallback is still active for migration compatibility.

**Action:**
- Define closure criteria for automerge fallback reads.
- Once safe, simplify read paths and retain only necessary archival/recovery support.

**Closure criteria (all required):**
1. **Read-path parity window:** snapshot-first reads succeed without automerge fallback for **28 consecutive days**.
2. **Fallback read incidence:** automerge-fallback read count is **0** across the observation window.
3. **Write freshness guarantee:** all active writers in support window are confirmed to write snapshot format for affected models/tables.
4. **Recovery carve-out decision:** archival/time-travel paths are explicitly reviewed and either:
   - kept with isolated recovery-only fallback, or
   - migrated to snapshot-only with documented rationale.
5. **Removal safety review:** one explicit sign-off from WG-SYNC/WG-MODEL owners confirming no compatibility blockers.

**Evidence collection process:**
1. Add/confirm structured marker for fallback usage, e.g.
   `dual_format_fallback_read table=<name> key=<id> reason=<missing_snapshot|decode_error|migration>`.
2. Track per table/model:
   - total read count
   - fallback read count
   - fallback reason distribution
   - last fallback timestamp
3. Maintain an **L4 evidence log** table for each release window and link it in the removal PR.
4. For closure PR, include:
   - zero-use window proof
   - table/model coverage list
   - archival/recovery carve-out decision
   - updated docs reflecting fallback retirement status
5. If any fallback read occurs, keep current behavior, log blocker details, and restart the 28-day window.

**L4 evidence log template:**

| Window (UTC) | Table/Model | Total reads | Fallback reads | Last fallback read | Fallback reasons | Notes |
|---|---|---:|---:|---|---|---|
| YYYY-MM-DD..YYYY-MM-DD | example_table | 0 | 0 | none | none | |

Effort: Medium (measure-first)

---

### L5. User model migration registry readiness

**Files:** `src/helpers/migration.rs`, `src/models/user/mod.rs`

Migration framework is in place with no breaking migrations registered yet.

**Action:**
- Add a migration playbook section (trigger conditions, rollout, rollback).
- Ensure stale-rewrite behavior has visibility in activity/debug reporting.

**Current state snapshot:**
- `MIGRATION_REGISTRY` exists and `register_migrations(...)` is intentionally empty (no breaking migrations registered yet).
- Stale rewrite queue paths already route failures through `report_nonfatal(...)` in `src/helpers/migration.rs`.

**Readiness playbook:**
1. **Trigger condition:** register a migration only for schema changes that Cap'n Proto compatibility cannot handle (breaking rename/semantic reinterpretation/removal).
2. **Pre-rollout checks:**
   - Add migration entry in `src/helpers/migration.rs` with `from -> to` step.
   - Verify `CURRENT_VERSION` bump in target model (`src/models/user/mod.rs` or affected model file).
   - Verify migration chain coverage for every intermediate version.
3. **Rollout:**
   - Ship migration and keep stale rewrite enqueue path enabled.
   - Monitor activity/debug surfaces for `helpers.migration` failures.
4. **Rollback rule:**
   - If migration errors spike, stop adding new migration steps, keep compatibility reads, and patch forward with corrective migration in next release.
5. **Exit criteria for each migration:**
   - No migration failures observed across one support window.
   - No stale-version rewrites queued for that step in the observation period.

Effort: Quick win

---

### L6. Fallback module behavior consistency (platform plugins)

**Files:**
- `src/helpers/platform/qr_scanner.rs`
- `src/helpers/crypto/biometric.rs`
- `src/helpers/platform/deep_link.rs`

Fallback modules return sentinel defaults (`false` / empty strings) with per-file
differences.

**Action:**
- Normalize fallback semantics and user messaging consistency.
- Route fallback-triggered user-impacting failures through E4/E6 reporting path.

Effort: Medium

---

### L7. Reserved/legacy comments registry for explicit disposition

**Files:** `src/compression/training_queue.rs`, schema-related modules

There are reserved/future-optimization legacy comments that may become stale.

**Action:**
- Maintain a small “reserved/legacy status” index in docs.
- Mark each as: active, deferred, or removable.

**Reserved/legacy status index (initial):**

| Location | Legacy/Reserved note | Status | Owner | Review trigger |
|---|---|---|---|---|
| `src/compression/training_queue.rs` | Comment references `learned_samples.capnp` reserved schema for future optimization | Deferred | WG-COMP | Revisit when training queue payload format changes |
| `src/models/user/store.rs` | Legacy cleanup for `oo_chat_contacts` and `oo_chat_conv_idx` | Removable (retired) | WG-MODEL + WG-SYNC | Removed in forced-retirement pass (2026-04-05); keep row as historical disposition record |
| `src/helpers/migration.rs` | Migration registry scaffold present with no breaking migrations registered | Active | WG-MODEL | Revisit when first breaking migration is proposed |

**Index maintenance rule:**
- Any newly added "legacy", "reserved", or compatibility-only comment must be added to this index in the same PR with status (`active`/`deferred`/`removable`) and a concrete review trigger.

Effort: Quick win (doc)

---

## Legacy parallelization mapping

### Legacy Wave LW1 (parallel with W1/W2)
- L2 (planning/criteria)
- L5
- L7

### Legacy Wave LW2 (parallel with W3/W4)
- L3
- L6

### Legacy Wave LW3 (parallel with W5, measure-first)
- L1
- L4

Status update (2026-04-05): L1/L4 measurement instrumentation is implemented.
Observation windows for legacy compression fallback incidence and dual-format
fallback-read incidence can begin immediately.

### Legacy ownership
- L1/L4 -> WG-COMP + WG-SYNC
- L2/L5 -> WG-MODEL + WG-SYNC
- L3 -> WG-CHAT
- L6 -> WG-CLEANUP + WG-ERR
- L7 -> WG-CLEANUP

### Tracking update

| Finding Set | Count | Primary Wave | Owner Group |
|-------------|-------|--------------|-------------|
| Priority Items (1-12) | 12 | W1-W5 | Mixed |
| A-items (A1-A12) | 12 | W2-W5 | Sync/Comp/Model/Cleanup |
| B-items (B1-B14) | 14 | W1-W5 | Model/Comp/Cleanup |
| C-items (C1-C9) | 9 | W1-W4 | Sync/Chat/Cleanup |
| E-items (E1-E8) | 8 | W0-W4 | Error/UI |
| L-items (L1-L7) | 7 | LW1-LW3 | Legacy cross-cutting |

Total findings (including legacy): **62**

---

## Progress Update (2026-04-05)

Completed in this pass (docs closure):

- **E1 (docs closure):** added and aligned explicit error-surfacing policy matrix across project docs:
  - `README.md` now includes `## Error Surfacing Policy (E1)` with the 4-class matrix (inline, ErrorBoundary, background activity, logging-only cleanup)
  - `AGENTS.md` rules already matched this matrix; wording reviewed and left aligned (no rule changes needed)
  - this section now treats the matrix above as canonical and mirrored in README

Completed in this pass:

- **E6 (partial):** added shared reporting helpers in `src/helpers/sync/background_errors.rs`:
  - `report_nonfatal(domain, context, error)`
  - `spawn_report(domain, context, task)`
- **E5 (partial):** migrated selected background/discard paths to the shared helpers:
  - `src/helpers/sync/store_trait.rs` stale snapshot repack + compaction spawn path
  - `src/compression/recompression.rs` cycle failure + old dictionary cleanup path
- **Cleanup verification fixes:**
  - removed unused re-export from `src/helpers/mod.rs`
  - removed unused `bail` import in `src/veilid/store.rs`
  - handled must-use open descriptor in `src/chat/manager.rs`

Completed in this pass (interactive + registration focus):

- **Interactive error surfacing (E7/E8 partial):** moved user-interaction internal failures to inline user-safe messages near active inputs/actions:
  - `src/components/auth/login_signup.rs`
  - `src/components/auth/pairing.rs`
  - `src/components/features/totp.rs`
  - `src/components/features/chat/add_contact.rs`
  - `src/components/settings/security/password_change.rs`
  - `src/components/settings/security/biometric_toggle.rs`
  - `src/components/overlays/post_register.rs`
- **Overlay action failures visible to user (E5 partial):**
  - `src/components/overlays/mod.rs` adds `report_overlay_error(...)`
  - `src/components/overlays/activity_timeline_row.rs` now reports retry/dismiss failures and opens Activity modal
- **Item 2 (partial):** reduced handler boilerplate in `src/sync/init.rs` with `identity_sync_entry!` and `conv_sync_entry!` macros.
- **Item 4 (partial):** moved business logic out of `sync/init.rs` into `src/identity/sync_ops.rs`:
  - `create_identity(...)`
  - `reencrypt_subkeys(...)`

Completed in this pass (background visibility rollout):

- **E5/E6 (expanded):** replaced warn-only background failure handling with shared reporting (`report_nonfatal`) in:
  - `src/sync/queue.rs` (operation failure, DLQ move, backoff update, completion remove)
  - `src/compression/trainer.rs` (training-cycle failure, dict-publish enqueue failure)
- **Background UI surfacing (E5 partial):** routed additional user-impacting background failures into Activity modal via `report_overlay_error(...)`:
  - `src/chat/signal.rs` (route publish failure, invite handling failure)
  - `src/identity/watcher.rs` (identity pull and child sync failure paths)

Verification:

- `cargo check` ✅
- `cargo clippy -- -D warnings` ✅

Completed in this pass (continuing Item 2/4 closure):

- **Item 2 (expanded):** reduced remaining identity registration boilerplate in `src/sync/init.rs` by converting two bespoke `HandlerEntry` blocks to shared entry macros:
  - `OpType::ProfileAndSecurity` now uses `identity_ctx_entry!`
  - `OpType::Pointers` now uses `identity_ctx_entry!`
- **Item 4 (expanded):** moved remaining identity sync business logic out of registration file into `src/identity/sync_ops.rs`:
  - added `sync_profile_and_security(...)`
  - added `sync_pointers(...)`
  - `src/sync/init.rs` now delegates these behaviors to identity-domain functions

Verification (this pass, per current migration-phase policy):

- `cargo check` ✅
- `dotenvx run -- ~/.cargo/bin/dx build --platform desktop` ✅ (completed successfully; command exceeded tool timeout but build log shows success)

Completed in this pass (continued execution):

- **Item 4 (expanded):** extracted remaining system-level business logic from registration file:
  - added `src/sync/system_ops.rs` with:
    - `sync_app_state(...)`
    - `sync_directory(...)`
  - `src/sync/init.rs` now delegates system handlers to `system_ops`
- **E6 (expanded):** adopted shared reporting helper wrapper for a detached pairing background workflow:
  - `src/models/user/pairing.rs` now uses `spawn_report("user.pairing", ...)` for post-login hydration flow
- **E5/E6 (expanded):** replaced silent deletes in training cleanup with visible non-fatal reporting:
  - `src/compression/training_queue.rs::delete_all_for_account(...)` now reports all delete failures via `report_nonfatal(...)`
- **E5 (expanded):** routed pairing hydration conversation-hydrate failures into background-visible channel:
  - `src/chat/record.rs::hydrate_all_conversations(...)` now reports load/parse/permit/hydrate failures via `report_nonfatal(...)`

Verification (this pass):

- `cargo check` ✅
- `cargo clippy -- -D warnings` ✅

Completed in this pass (C6 docs discoverability closure):

- **C6 (implemented):** added and aligned a maintainable global-state discoverability index with explicit ownership/lifecycle guidance:
  - `README.md` now includes `### Global State Index` under the global-state governance area, listing key signals/statics/caches with owner modules and lifecycle notes.
  - `AGENTS.md` global-state governance now explicitly requires keeping `README.md § Global State Index` in sync when globals/statics/caches are added, removed, renamed, or reassigned.
  - scope is intentionally documentation-only (no behavior changes).

Completed in this pass (B8 + A12 + L6 platform boundary cleanup):

- **B8 (implemented):** extracted shared FFI boundary helpers in `src/helpers/ffi_boundary.rs`:
  - `parse_ffi_bool(...)`
  - `parse_ffi_bool_result(...)`
  - `normalize_ffi_result_string(...)`
- **A12 (implemented):** reduced duplicated platform-shape ceremony in `src/helpers/platform/qr_scanner.rs`:
  - extracted `plugin_can_scan(...)`, `plugin_scan(...)`, `plugin_scan_image(...)`
  - added shared native async wrapper `run_native_scan(...)` for blocking FFI dispatch + join-error handling
- **L6 (implemented):** normalized fallback/reporting behavior in platform plugin bridges:
  - `src/helpers/crypto/biometric.rs` now routes plugin-unavailable and async join failures through `report_nonfatal(...)`
  - `src/helpers/platform/deep_link.rs` now routes plugin-unavailable failures through `report_nonfatal(...)`
  - `src/helpers/platform/qr_scanner.rs` now routes plugin-unavailable and blocking-task join failures through `report_nonfatal(...)`
  - kept API return semantics stable (`false` / empty-string fallbacks) across wasm/native
- **Docs sync:** added `helpers/ffi_boundary.rs` to helper inventories in:
  - `README.md` project structure tree
  - `AGENTS.md` key components table
- `dotenvx run -- ~/.cargo/bin/dx build --platform desktop` ✅

Completed in this pass (next backlog tranche):

- **B9 (implemented):** consolidated repetitive model persistence wrappers with a default trait method:
  - added `CrdtModel::persist_and_sync(&self, &UserCtx)` in `src/helpers/sync/store_trait.rs`
  - updated call sites in:
    - `src/models/totp.rs`
    - `src/chat/contact.rs`
    - `src/chat/conversation.rs`
    - `src/models/app_state.rs`
- **Item 6 (implemented):** added shared settings modal opener helper and migrated the account delete-modal open path:
  - new `src/components/settings/modal.rs` (`use_modal_opener("...")`)
  - wired in `src/components/settings/mod.rs`
  - consumed in `src/components/settings/account.rs`
- **B12 (implemented):** introduced concrete `spawn_session_scoped` helper and adopted it in long-lived background loops:
  - `src/helpers/session.rs` now exports `spawn_session_scoped(...)`
  - adopted in:
    - `src/compression/trainer.rs::spawn_trainer`
    - `src/compression/recompression.rs::spawn_recompressor`
- **E6 (expanded):** additional non-fatal background visibility integrations completed while implementing above items.

Verification (this pass):

- `cargo check` ✅
- `cargo clippy -- -D warnings` ✅
- `dotenvx run -- ~/.cargo/bin/dx build --platform desktop` ✅

Completed in this pass (continued plan execution):

- **B9 (implemented):** consolidated repeated `persist_and_sync` wrappers through a `CrdtModel` default helper:
  - added `CrdtModel::persist_and_sync(&self, &UserCtx)` in `src/helpers/sync/store_trait.rs`
  - updated wrapper call sites in:
    - `src/models/totp.rs`
    - `src/chat/contact.rs`
    - `src/chat/conversation.rs`
    - `src/models/app_state.rs`
- **Item 6 / modal helper (implemented):** introduced shared modal opener helper and migrated account delete modal trigger:
  - added `src/components/settings/modal.rs` (`use_modal_opener(...)`)
  - registered module in `src/components/settings/mod.rs`
  - `src/components/settings/account.rs` now uses `use_modal_opener("delete-confirm-modal")`
- **B12 (implemented):** reintroduced concrete `spawn_session_scoped` helper and adopted it in long-lived background loops:
  - added `spawn_session_scoped(...)` to `src/helpers/session.rs`
  - adopted in:
    - `src/compression/trainer.rs::spawn_trainer`
    - `src/compression/recompression.rs::spawn_recompressor`

Verification (this pass):

- `cargo check` ✅
- `cargo clippy -- -D warnings` ✅
- `dotenvx run -- ~/.cargo/bin/dx build --platform desktop` ✅

Completed in this pass (queue/status/reporting continuation):

- **C9/A1 (implemented):** normalized `pending_ops` mutation flows around shared table/index helpers in `src/sync/pending_ops.rs`:
  - extracted table helpers (`load_pending_opt`, `load_dead_letter_opt`, `store_pending`, `store_dead_letter`, `delete_pending`, `delete_dead_letter`)
  - added index transition helpers (`upsert_pending_with_dedup`, `remove_pending_and_dedup`, `move_pending_to_dead_letter`, `retry_from_dead_letter`, `dismiss_dead_letter`)
  - updated `enqueue`, `update_op`, `remove`, `move_to_dead_letter`, `retry_from_dead_letter`, `dismiss_from_dead_letter` to use those helpers
- **C7 (implemented):** moved retry backoff constants to `src/sync/pending_ops.rs` (`BACKOFF_BASE_MS`, `MAX_BACKOFF_MS`) and consumed them from `src/sync/queue.rs`.
- **B3 (implemented):** added RAII lifecycle guard in `src/compression/trainer.rs` to enforce `TRAINING_STATUS` transitions consistently (`TrainingStatusGuard`).
- **E5/E6 (expanded):** broadened non-fatal background reporting in detached/background paths:
  - `src/router/helpers.rs` now reports persist failures via `report_nonfatal(...)`
  - `src/chat/manager.rs` reports watch lifecycle failures (`cancel`, `close`, `open/watch`, `re-watch`, `renew`) via `report_nonfatal(...)`
  - `src/chat/local_store.rs` stale snapshot repack now uses `spawn_report(...)`

Verification (this continuation pass):

- `cargo check` ✅
- `cargo clippy -- -D warnings` ✅
- `dotenvx run -- ~/.cargo/bin/dx build --platform desktop` ✅

Completed in this pass (continued partial-closure work):

- **Item 2 (expanded):** reduced remaining registration boilerplate in `src/sync/init.rs` by adding targeted entry macros:
  - `identity_ctx_entry!` for identity-context handlers that need operation payload + context
  - `no_ctx_entry!` for context-free handlers
  - applied to `AppState`, `Directory`, and `CreateIdentity` registration entries
- **E6 (expanded):** removed additional silent detached-task failure in sample auto-flush path:
  - `src/compression/samples.rs` auto-flush now reports failures via `report_nonfatal(...)`
- **E5/E6 (expanded):** broadened non-fatal background reporting in additional paths:
  - `src/models/user/password.rs` now reports remembered-password-hash update failure and immediate re-encryption fallback via `report_nonfatal(...)`
  - `src/identity/context.rs` now reports cleared-pointer persist failure via `report_nonfatal(...)`
  - `src/veilid/change_dispatcher.rs` now reports permit acquisition failure via `report_nonfatal(...)`

Verification (this pass):

- `cargo check` ✅
- `cargo clippy -- -D warnings` ✅
- `dotenvx run -- ~/.cargo/bin/dx build --platform desktop` ✅

Completed in this pass (A9 guardrail encapsulation):

- **A9 (implemented):** tightened sample-collector cache boundaries in `src/compression/samples.rs` without changing behavior:
  - introduced `PatternCaches` as the only `SampleCollector` cache surface (chat/structured insert + snapshot + clear)
  - split `LruCache::push` internals into `upsert`, `move_existing_to_mru`, and `evict_oldest_if_full` to isolate reorder/evict mechanics
  - documented the intentional O(n) recency reposition scan and explicit revisit trigger (profiling-demonstrated hotspot at current bounded capacity)

Verification (this pass):

- `cargo check` ❌ (blocked by pre-existing `CONV_TABLE_COLS` unresolved symbol in `src/chat/local_store.rs:205`)
- `cargo clippy -- -D warnings` ❌ (same pre-existing unresolved symbol in `src/chat/local_store.rs:205`)

Superseded pending snapshot:

- This checkpoint-level pending list is superseded by the authoritative pending list at the end of this file.

Completed in this pass (C5):

- **C5 (implemented):** consolidated dual-format table constants across sync/chat storage:
  - added shared `DUAL_FORMAT_TABLE_COLS` in `src/helpers/sync/store_trait.rs`
  - replaced local `CONV_TABLE_COLS` usage in `src/chat/local_store.rs`
  - updated `store_trait` table calls to use the shared constant

Verification (this pass):

- `cargo check` ✅
- `cargo clippy -- -D warnings` ✅

---

## Progress Update (2026-04-05, normalization pass)

Completed/updated status from the most recent implementation passes:

- **Item 5 (split work):** substantial decomposition completed across both targeted UI hotspots:
  - `src/components/auth/pairing.rs` split along share/pairing/validation-action boundaries
  - `src/components/shared/qr_scanner_overlay.rs` split along camera/session lifecycle, decode flow, and presentation boundaries
- **C8 (hook decomposition):** decomposition is active and stable in `src/chat/hooks.rs` via internal helpers (`use_message_flow`, `use_watch_lifecycle`, `use_typing_state`, `use_send_typing`) while preserving the external `use_chat_store` API; full file/module split remains optional follow-up.
- **E5/E6 (saturation update):** background-failure visibility/reporting has been broadly rolled out through core sync/chat/identity/compression/veilid/router/platform paths using `report_nonfatal(...)` and `spawn_report(...)`; remaining work is targeted tail-audit, not foundational infrastructure.
- **B7 (targeted cleanup):** targeted allocation/ownership cleanup in identified hot paths has been performed (focused clone/to-string reductions where ownership transfer was unnecessary), with no broad risky codemod sweep.
- **Item 12 (targeted cleanup):** targeted `let _ =` cleanup in non-cleanup/user-impacting paths has been performed; intentional cleanup/best-effort discards remain by design.
- **C6 (done):** global state discoverability/index documentation is implemented and synced in `README.md` and governance guidance in `AGENTS.md`.

## Authoritative Pending List (current)

- **Item 2 (tail):** optional final pass to normalize any remaining bespoke handler-entry shapes in `src/sync/init.rs` where readability still benefits.
- **Item 4 (tail):** confirm `src/sync/init.rs` remains registry-only and extract any newly introduced business logic if it appears.
- **C8 (optional hard split):** if stricter boundaries are desired, promote current internal helper decomposition into separate hooks/modules (`use_messages`, `use_typing`, `use_conv_watch`).
- **E5/E6 (tail audit):** continue selective conversion of remaining warn-only/background paths only where user impact is clear; keep intentional low-signal cleanup paths non-intrusive.
- **Measure-first/optional tracks remain open by design:** Item 10, A3, B1, B10, B13, B14, L1, L2, L3, L4.

---

## Final Authoritative Status (2026-04-05, session closeout)

This block is the authoritative closeout for this session and supersedes the
checkpoint-style pending snapshots above. Prior history is intentionally kept
for auditability.

### Completed in this session (authoritative)

- **Item 2/4 tail closure (sync init):** completed final normalization work so
  `src/sync/init.rs` remains focused on registration/delegation; tail handler
  entry and extraction improvements are closed for this round.
- **Item 5 split completion:** completed the planned split work in both target
  hotspots:
  - `src/components/auth/pairing.rs`
  - `src/components/shared/qr_scanner_overlay.rs`
- **C8 hard split completion:** completed module-level hook split for chat hook
  responsibilities (new hook modules), with stable external behavior.
- **E5/E6 tail audit conversions:** completed additional targeted conversion of
  remaining user-impacting warn/discard paths across auth/settings/overlay/
  component surfaces to consistent non-fatal reporting flows.
- **B7 targeted allocation cleanup:** completed focused clone/to-string cleanup
  updates in selected hotspots where ownership transfer was not required.
- **Item 12 targeted let-discard cleanup:** completed another targeted pass;
  non-cleanup/user-impacting `let _ =` cases were converted, while intentional
  cleanup/best-effort discards remain explicitly by design.
- **L1/L4 instrumentation status:** instrumentation for legacy-compression
  fallback (L1) and dual-format fallback-read tracking (L4) is in place and
  active for evidence collection windows.
- **A3 implementation closure:** `src/compression/codec.rs` now uses extracted
  framed/decode/domain helpers (`parse_framed_compressed`,
  `decode_framed_payload`, `decompress_for_domain_blocking`,
  `decompress_with_version_blocking`) and explicit fallback marker routing,
  satisfying the planned readability/branch-clarity split without behavior
  change.
- **L3 instrumentation closure (partial):** legacy chat parser format inventory
  and telemetry markers are implemented in `src/chat/chat_helpers.rs`
  (`chat_parser_legacy_format` + format tags); remaining work is retirement
  policy/timeline and eventual branch removal after no-use evidence.
- **Item 10 decision:** measured and accepted as **no change for now**; tiny-
  payload dict fast-path remains deferred pending new performance evidence.

### Remaining work by disposition (authoritative)

This section is superseded by later closeout updates in this file:

- `## Progress Update (2026-04-05, forced legacy retirement + Item 10 execution)`
- `## Progress Update (2026-04-05, final deferred-item closure)`

No active remaining items from this older disposition block should be considered
open after those superseding updates.

### Review cadence for remaining items

- Superseded by later closeout sections noted above.

---

## Progress Update (2026-04-05, tail-audit continuation)

Completed in this pass (targeted E5/E6 + Item 12 tail cleanup):

- **E5/E6 tail conversion:** upgraded settings modal open failure from silent
  best-effort discard to background-visible reporting:
  - `src/components/settings/modal.rs` now routes `showModal()` invocation
    failure through `report_nonfatal("settings.modal", ...)` on wasm.
- **Item 12 tail cleanup:** removed no-op `let _ =` reactive reads in active
  user-facing flows:
  - `src/components/settings/snapshots.rs` (`reload()` dependency read)
  - `src/chat/message_send_flow.rs` (`meta_version()` dependency read)
- **Settings snapshots logging normalization:** removed redundant local
  `warn!` in favor of existing centralized non-fatal routing in
  `src/components/settings/snapshots.rs` (still user-visible through Activity).

Validation (policy-compliant):

- `cargo check` ✅ (passes; warnings remain, consistent with existing baseline)

Disposition update:

- **E5/E6 tail audit:** further narrowed; remaining warn/discard paths are now
  predominantly intentional cleanup/best-effort or low-signal guardrails.
- **Item 12 targeted cleanup:** further narrowed; no additional high-confidence
  user-impacting `let _ =` tails were identified in this pass.

---

## Progress Update (2026-04-05, parallel tail-audit sweep)

Completed in this pass (parallelized continuation over independent domains):

- **Chat/watch E5/E6 saturation:** removed remaining duplicate warn+report patterns
  in chat/watch lifecycle paths where non-fatal reporting already provided visibility:
  - `src/chat/manager.rs`
  - `src/chat/signal.rs`
  - `src/chat/record.rs`
- **Identity/router/veilid reporting normalization:** removed duplicate warn-only
  lines adjacent to `report_nonfatal(...)` in additional detached/background flows
  while preserving behavior and user-facing surfaces:
  - `src/identity/sync_ops.rs`
  - `src/identity/watcher.rs`
  - `src/router/helpers.rs`
  - `src/veilid/change_dispatcher.rs`
  - `src/veilid/core/updates.rs`
  - `src/identity/context.rs` (kept intentional stale-record warning)
- **Item 12 targeted cleanup (expanded):** removed additional no-op reactive/value
  discard patterns in user-facing and startup paths where explicit ignore was
  unnecessary:
  - `src/components/features/totp.rs` (`tick()` dependency read)
  - `src/components/features/chat/chat_list.rs` (`reload_trigger()` / `meta_version()` reads)
  - `src/main.rs`, `src/chat/manager.rs`, `src/models/user/password.rs`,
    `src/helpers/crypto/encryption.rs` (must-use warmup/open calls switched to
    explicit `drop(...)` where value is intentionally discarded)

Validation (policy-compliant):

- `cargo check` ✅ (passes; warnings remain in existing baseline categories)

Disposition update:

- **E5/E6 tail audit:** effectively closed for user-impacting background paths in
  chat/components/identity/router/veilid touched this cycle; remaining `warn!`
  calls are now primarily guardrails/telemetry markers (`dual_format_fallback_read`,
  migration/compression diagnostics, inline send guardrails) or centralized
  `report_nonfatal` logger output.
- **Item 12 targeted cleanup:** effectively closed for user-impacting paths;
  remaining `let _ =` callsites are intentional best-effort cleanup/interop/channel
  semantics (route release, scanner teardown callbacks, channel send cleanup,
  close-record cleanup, formatting helper ignore).

Post-pass verification note:

- Final `cargo check` after this sweep remains ✅.
- Remaining `warn!` and `let _ =` callsites are consistent with intentional
  guardrail/telemetry and cleanup/interop semantics for this cycle.

---

## Progress Update (2026-04-05, forced legacy retirement + Item 10 execution)

Completed in this pass (explicitly executing previously gated/no-change items):

- **L1 forced retirement:** removed legacy compression decode fallbacks from
  `src/compression/codec.rs`.
  - Structured decode now requires framed payloads with an 8-byte version header.
  - Structured decode now requires exact dictionary-version availability.
  - Removed legacy/frame/plain-compat fallback paths and marker emission used for
    fallback-incidence windows.
- **L4 forced retirement:** removed local dual-format fallback reads.
  - `src/helpers/sync/store_trait.rs`: `load_local` no longer falls back to
    `COL_AUTOMERGE` when `COL_SNAPSHOT` is missing.
  - `src/chat/local_store.rs`: conversation load path now uses snapshot-only
    local reads.
- **L3 forced retirement:** removed legacy parser compatibility branches from
  `src/chat/chat_helpers.rs`.
  - Removed support for legacy query-param chat links and legacy slash `data`
    variant.
  - Removed optional third-field acceptance (`username|dht_key|...`) in contact
    payload parsing.
- **L2 forced retirement:** removed pre-`CrdtModel` legacy table cleanup branch
  from `src/models/user/store.rs` (`oo_chat_contacts`, `oo_chat_conv_idx`).
- **Item 10 implemented:** added tiny-payload bypass path for dictionary-table
  storage in `src/veilid/table_store.rs`.
  - New envelope format with mode byte enables raw storage for tiny dict blobs
    and plain-zstd for larger blobs.
  - `load_dict_opt` preserves backward compatibility with previously stored
    pre-envelope compressed dict entries.

Documentation alignment in same pass:

- Updated `README.md` compression/dual-format behavior notes.
- Updated `AGENTS.md` with strict compression decode and snapshot-authoritative
  local-read policy.
- Updated `docs/compression.md` decompression flow to strict versioned decode.

Disposition change:

- Prior evidence-window gating for **L1/L3/L4** and compatibility-gate retention
  for **L2** are superseded by this forced-retirement pass.
- Prior no-change disposition for **Item 10** is superseded by implementation.

---

## Progress Update (2026-04-05, final deferred-item closure)

Completed in this pass (closing prior deferred/governance-only items):

- **B10 implemented:** status-signal shared mutation pattern is now explicitly
  treated as complete (`src/helpers/sync/signal_mutation.rs` + adoption in
  `sync_status.rs`, `training_status.rs`, `upgrade_status.rs`).
- **B13 closed (governance-complete):** `models/user` service-boundary guidance
  is codified and enforced in `AGENTS.md` (`crypto ops`, `session/auth ops`,
  `store/sync ops`); no additional refactor required to satisfy this item.
- **B14 implemented:** catch-all helper re-export drift tightened by removing
  broad sync re-exports from `src/helpers/mod.rs` and switching callsites to
  explicit module paths (`helpers::sync::...`), aligned with `AGENTS.md`
  module-boundary rules.
- **L5/L7 status alignment:** migration-readiness and reserved/legacy index
  entries updated to reflect current retired paths and historical disposition.

Final disposition:

- Open-item count in this review plan is now **0** for this cycle.
- Any future additions should be appended as new findings with explicit status,
  not inferred from superseded historical blocks.
