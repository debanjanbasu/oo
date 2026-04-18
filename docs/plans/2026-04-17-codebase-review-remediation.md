# Codebase Review Remediation Implementation Plan

> **Implementation note:** Execute this plan task-by-task. Track work with `- [ ]`.

**Goal:** Fix 2026-04-17 review bugs + broken user flows first, then land biggest hot-path perf/simplify wins.

**Architecture:** Land small, low-blast-radius patches in risk order *within each subsystem*, but execute file-isolated subsystems in parallel via separate worktrees/branches: queue correctness, chat correctness, auth/session, platform/deep-link/landing, UI/status, storage/compression. Merge rule: correctness before perf in same files. Update `README.md` + `AGENTS.md` when runtime behavior or documented invariants change.

**Tech Stack:** Rust nightly, Dioxus, Veilid, Automerge/autosurgeon, recapn Cap'n Proto, Tailwind/DaisyUI, Astro.

---

## Scope and Sequencing

- Phase 1: Stop silent data loss + stale-mutation classes.
- Phase 2: Fix chat invite, hydration, watcher, signal correctness.
- Phase 3: Fix auth, pairing, PIN, session correctness.
- Phase 4: Fix startup, route restore, deep-link, landing dead ends.
- Phase 5: Fix accessibility, copy, misleading UI state.
- Phase 6: Cut hot-path latency, lock contention, clone churn, duplicate scaffolding.

## Verification Baseline

- Rust code task: run `cargo check`; `cargo clippy -- -D warnings`; `dotenvx run -- ~/.cargo/bin/dx build --platform macos`
- Web-rendered / route / deep-link task: also run `dotenvx run -- ~/.cargo/bin/dx build --platform web`
- Testing policy: no new tests by default. Prefer targeted manual verify + required build/lint commands.

## Second-Pass Verification Corrections

- Queue fix scope is broader than row-deletion safety: stale squashed ops currently still reach `handler::dispatch()` because the drain loop never re-checks currentness before execution. Task 1 must block stale side effects, not only stale queue mutations.
- Chat signal authentication needs wire work, not only handler checks: `Typing` / `StopTyping` carry `sender_identity`, but `ReadUpTo` and `NewData` do not. Task 2 therefore needs a signal-schema upgrade or trusted route→identity derivation before full roster validation is possible.
- Universal-link remediation is end-to-end: association files alone are insufficient. `share_urls.rs`, landing page routing, `platform/deep_link.rs`, `chat_helpers::parse_contact_input`, and `user::pairing_crypto::extract_pairing_payload` all currently assume fragment URLs.
- Compression pooling must preserve correctness under concurrent dictionary swaps. `codec::compress()` and `veilid::store::compress_and_encrypt()` currently read version and dict from separate sources; Task 11 must take one atomic `(version, dict)` snapshot per write before pooling/refactors land.
- Session cleanup is incomplete today. `clear_session()` resets route/meta/sync state but leaves user-scoped invite/toast/hydration globals alive; tasks that touch logout/session semantics must clear them or make them account-scoped.

## Deep-Review Corrections (2026-04-17)

These notes supersede stale or misframed items elsewhere in this file after a full source re-check.

- `REF-01` remains a strong cleanup target, but it is **not** a hard prerequisite for fixing stale auth/pair/share results. Smaller per-screen stale-result fixes can land first if that lowers blast radius.
- Task 8 scope correction: hidden-`ActivityModal` gating (`OPT-18` / `RD-GPT-41`) is largely already in place via early visibility checks. Keep it as a regression check, not mandatory remediation work. `OPT-17` should target the list-invalidating `CONVERSATION_META` checksum/fold only — `conv_meta_lookup` is already memoized. `RD-GPT-39` is performance/polish, not a correctness blocker.
- Fold these underrepresented confirmed findings directly into task acceptance criteria: `DATA-03` + `CONC-12` → Task 2; `ERR-17` + `ERR-08` + `DATA-04` → Task 3; `ACC-01` → Task 6; `PLAT-05` → Task 7; `DATA-07` → Task 10.
- Do **not** implement the following as active bugs unless new evidence appears: `SEC-01`, `CONC-10/16`, `ERR-16`, `DATA-08`, `PLAT-08`.

## Findings Inventory

### Auth / Pairing / Session

- `AUTH-01` High — `src/components/auth/login_signup.rs:74-100` — stale auth checked only before `await`; slow old result can admit wrong user/show wrong status. *[V4 nuance: `admit_user` epoch guard narrows the race window significantly, but a narrow pre-epoch race still exists.]*
- `AUTH-02` Critical — `src/user/pairing.rs:47-53,202-223` — re-pair same identity mints fresh `account_id`; can orphan local CRDT/chat/app data under old id.
- `AUTH-03` High — `src/components/auth/pairing.rs:246-279`, `src/components/auth/pairing/flow.rs:154-160` — stale pair attempt checked only before `await`; old result can admit wrong identity/show wrong error.
- `AUTH-04` Medium — `src/components/auth/pin_gate.rs:35-38,77-99`, `src/user/password.rs:145-181` — PIN cooldown lives in component state; remount/restart bypass lockout timing. *[V4 nuance: persistent attempt counter in `load_pin_attempts` survives remount; only the cooldown *timer* is component-local. Fix should target the timer, not the counter.]*
- `AUTH-05` Medium — `src/user/password.rs:149-152`, `src/components/auth/pin_gate.rs:101-113` — PIN counter load failure maps to hard lockout + wipes pending session.
- `AUTH-06` Medium — `src/components/auth/login_signup.rs:55-83`, `src/user/auth.rs:63-69,267-286` — credential precheck mutates remember-me + last-active before explicit login completes.
- `AUTH-07` Medium — `src/components/auth/pairing.rs:82-116` — share-mode stale result is checked only before `await`; slow old `generate_share()` can restore wrong-password error or QR for superseded input.
- `AUTH-08` Medium — `src/components/settings/security/pin_change.rs:118-136`, `src/user/password.rs:145-181` — `verify_pin()` errors are flattened to “Current PIN is incorrect”, hiding real lockout/storage failures in security settings.
- `AUTH-09` Medium — `src/session/phase.rs:113-120`, `src/chat/invite.rs:38`, `src/components/overlays/deep_link_toast.rs:19-30`, `src/storage/hydration_status.rs:38-75` — `clear_session()` does not clear user-scoped globals (`PENDING_INVITES`, deep-link toast, hydration status); stale invite/toast/hydration UI can leak across logout/account switch.

### Queue / Sync / Watchers

- `SYNC-01` Critical — `src/sync/pending_ops/mod.rs:197-200`, `src/sync/queue.rs:277-307` — squashed ops reuse same `id`; stale success can delete newer replacement row. *[V4 root cause: ID reuse in squash makes `is_current` ineffective — stale and current ops are indistinguishable by ID. Additionally, `handle_success` has NO `is_current` check at all, unlike `handle_failure`.]*
- `SYNC-02` Critical — `src/sync/pending_ops/mod.rs:197-200,434-439`, `src/sync/queue.rs:240-272,299-304` — stale failure can backoff/dead-letter newer replacement row because currentness check only compares dedup key to shared id. *[V4 nuance: `is_current` passes for stale ops precisely because squash reuses the same ID — the check is structurally broken, not just racey.]*
- `SYNC-03` High — `src/sync/pending_ops/mod.rs:184-216` — dedup/squash selection non-atomic; concurrent enqueue can leave duplicate active rows.
- `SYNC-04` High — `src/sync/pending_ops/mod.rs:280-315` — dead-letter retry can resurrect stale state over newer pending op with same dedup key.
- `SYNC-05` High — `src/veilid/change_dispatcher.rs:113-119` — `try_send` drops DHT change events on full channel; no replay/resync.
- `SYNC-06` High — `src/chat/watcher.rs:55-58,80-81` — watcher skips key-ring owner subkey (subkey 2). *[V4 correction: manifest is handled indirectly via `handle_roster_change` which loads and saves manifest. Only key-ring is truly unhandled.]*
- `SYNC-07` Medium — `src/chat/watcher.rs:76-89,96-123` — member feed-meta changes ignored; only head pages reload.
- `SYNC-08` Medium — `src/chat/watcher.rs:68-73,121-226` — watcher checks session epoch only before DHT work; late merge can mutate wrong session after logout/account switch.
- `SYNC-09` Medium — `src/sync/queue.rs:277-286` — completed-op delete failure falls back to in-memory forget only; row can replay after restart.
- `SYNC-10` Critical — `src/sync/queue.rs:294-306` — ready ops are executed without a pre-dispatch currentness/version check; a stale squashed op can still hit DHT side effects even if later success/failure handling no longer mutates newer queue state.

### Chat / Invite / Hydration / Signals

- `CHAT-01` High — `src/chat/invite.rs:215-223,240-243` — invite accept writes default `my_feed_meta` + enqueues `ConvFeedSync` before hydrating recipient feed; can overwrite existing DHT feed state. *[V4 correction: downgraded from Critical. Narrower than originally claimed — only a multi-device same-invite race, not a general overwrite. New invitee has no pre-existing local feed state; the risk is second-device acceptance overwriting first-device's DHT feed via `ConvFeedSync`.]*
- `CHAT-02` High — `src/chat/invite.rs:195-205,215-223` — invite accept loads manifest/roster/key-ring but not member pages/archive chain; existing history can open empty.
- `CHAT-03` High — `src/chat/invite.rs:155-174` — pending invite removed before `process_invite` succeeds; transient failure leaves no retry path.
- `CHAT-04` High — `src/chat/invite.rs:28-38,131-147` — pending invites are memory-only; vanish on restart/logout.
- `CHAT-05` High — `src/chat/message_send_flow.rs:422-438` — optimistic message insert happens before roster validation; early return leaves ghost sent message.
- `CHAT-06` High — `src/chat/watcher.rs:76-123` — watcher reloads only current head pages; never backfills feed-meta/archive gaps after rotation/offline window.
- `CHAT-07` High — `src/chat/chat_helpers.rs:223-235` — undo add-contact does not delete provisional conversation or cancel queued bootstrap/invite ops.
- `CHAT-08` Medium — `src/chat/signal/dispatch.rs:88-145` — `source_key` is checked for existence but not verified against roster membership; `ReadUpTo` receipts can be forged (cosmetic impact) and `NewData` signals can trigger DHT read amplification from non-members; full message injection is blocked by key-ring resolution but receipt/amplification exposure is real.
- `CHAT-09` Medium — `src/chat/record/hydration.rs:290-302` — hydration progress total counts malformed keys without marking progress; can stall below 100%.
- `CHAT-10` High — `src/chat/message_send_flow.rs:438` — roster-check early-return path is missing a `rollback_optimistic_message` call; the rollback helper is already used at line 444 for save failure but was omitted on this specific early return, leaving a ghost sent message when roster validation fails mid-send.
- `CHAT-11` High — `src/chat/signal/wire.rs:12-29`, `src/chat/signal/dispatch.rs:110-145` — `ReadUpTo` and `NewData` do not carry sender identity, so Task 2’s planned roster/auth enforcement cannot be completed without a signal-schema upgrade or a trusted route→identity derivation path.

### Routing / UI / Accessibility / Copy

- `ROUTE-01` High — `src/router/nav_layout.rs:301-315` — last-route restore runs even when current URL is an explicit deep link/bookmark.
- `ROUTE-02` High — `src/components/features/chat/chat_list.rs:291-295`, `src/components/features/chat/conversation_view.rs:91-95` — chat navigation uses raw anchors; can force full reload.
- `UI-01` Medium — `src/components/overlays/activity_modal.rs:103-117` — activity modal lacks focus handoff/trap; Escape close can fail for keyboard users.
- `UI-02` Medium — `src/components/features/chat/add_contact.rs:85-96` — add-contact overlay lacks `role="dialog"`, `aria-modal`, focus management, Escape close.
- `UI-03` Medium — `src/components/overlays/activity_bar.rs:74-85` — `AttachmentQuality::Unknown` rendered as `Offline` instead of neutral connecting/checking state.
- `UI-04` Medium — `src/components/overlays/activity_bar.rs:87-110,189-193` — DLQ failures trigger red alert state but omitted from numeric badge total.
- `UI-05` Medium — `src/components/settings/snapshots.rs:173-175,244-249` — snapshots page promises browse/restore flow but exposes no working restore action.
- `UI-06` Medium — `src/components/overlays/post_register/steps.rs:67-70`, `src/components/settings/profile.rs:68`, `src/user/validation.rs:71-76`, `src/config.rs:29-32` — DOB copy says 13+ while validator accepts ages 1-150.
- `UI-07` Low/Medium — `src/components/settings/security/pin_change.rs:55-60,87,105-110` — PIN hint says 4-8 digits while validator requires 6+.
- `UI-08` Low/Medium — `src/components/settings/security/password_change.rs:71-77` — password hint omits required special character.

### Startup / Landing / Build Robustness

- `LAND-01` Medium — `src/main.rs:83-89` — startup exits before UI if **compression codec init** or **sync handler registration** fails (note: actual Veilid network init happens in a `use_resource` covered by Dioxus error boundary and does not cause this hard-return).
- `LAND-02` High — `landing/public/.well-known/apple-app-site-association:6-8` — AASA rules match URL fragments; iOS universal links never evaluate fragments.
- `LAND-03` High — `landing/public/.well-known/assetlinks.json:3-7` — Android app links cannot verify because certificate fingerprints are empty.
- `LAND-04` Medium — `landing/src/pages/index.astro:55-78,141-144` — fallback text says install from store, but store buttons are disabled.
- `LAND-05` High — `landing/public/.well-known/apple-app-site-association:6` — AASA still uses placeholder `TEAMID.com.oo`; universal-link remediation needs real production Team ID, not just path fixes.
- `BUILD-01` Medium — `build.rs:58-60,179-184` — dictionary training assumes non-empty sample corpus; can fail build on empty/comment-only samples.
- `STARTUP-01` Medium — `src/veilid/core/api.rs:50-55`, `src/veilid/core/updates.rs:27-52` — `UPDATE_SENDER` is set inside a spawned task after `api_startup` is called; if `api_startup` fires the update callback before the spawned task executes, early `VeilidUpdate::Attachment` events are silently dropped, delaying watch reestablishment and route publication until the next network state change. *[V4 nuance: race window is narrow — sender is installed in spawned task that races `api_startup`. Silent drops (not crashes) occur for events before sender is set.]*
- `STARTUP-02` High — `src/veilid/core/updates.rs:27-39` — `update_callback()` uses `try_send`; a full update channel drops *all* Veilid event classes (`Attachment`, `AppMessage`, `RouteChange`, `ValueChange`, etc.) with no replay path.
- `SNAP-01` High — `src/storage/snapshots.rs:326-383` — `enforce_hard_cap` and `prune_entries` remove index entries from the in-memory vector and save the index *before* confirming blob deletion; a failed `table_store::delete` permanently orphans the blob with no recovery path.
- ~~`FEED-01`~~ **V4 DENIED** — `src/chat/record/feed_sync.rs:141-171` — originally claimed archive-chain pointer is written before first page to new DFLT. Verification shows pointer and data are written atomically within the archive record operation; `feed_meta` is returned to caller who writes it after success. Not a real bug. Remove from Task 10 scope.
- `FEED-02` Medium — `src/chat/record/feed_sync.rs:96-106,173-203` — first archive-record allocation is not idempotent; if the initial archive page/index write fails before local `archive_key` persistence, retries create additional orphan DFLT records.

### Performance / Simplification

- `OPT-01` High — `src/chat/signal/routes.rs:426` — `send_signal` fans out serially per device route; stale multi-device peers multiply timeout latency.
- `OPT-02` High — `src/sync/pending_ops/mod.rs:235,280,325`, `src/sync/queue.rs:225`, `src/storage/sync_status.rs:44` — queue + bulk retry call `refresh_sync_status()` too often; reread counts + rewrite signals per op.
- `OPT-03` High — `src/chat/record/hydration.rs:103-292` — hydration does too much serial DHT I/O for member pages, archive chains, archive pages.
- `OPT-04` High — `src/chat/storage/mod.rs:130`, `src/chat/storage/codec.rs:232`, `src/chat/message_send_flow.rs:405`, `src/chat/watcher.rs:155` — `as_message_page()` clones full `messages` vecs in hot send/watch/pack paths.
- `OPT-05` Medium — `src/chat/message_send_flow.rs:129`, `src/chat/watcher.rs:34,186` — send/watch hot paths repeatedly sort full message lists + allocate `String` dedup keys instead of keeping sorted/id-indexed invariants.
- `OPT-06` Medium — `src/chat/invite.rs:49,204,252`, `src/chat/manager.rs:194,236`, `src/sync/queue.rs:183`, `src/sync/pending_ops/mod.rs:352`, `src/chat/record/hydration.rs:292` — invite accept/watch management still reopen records or run serial loops where one shared bounded-concurrency helper would cut latency + duplication.
- `OPT-07` Medium — `src/chat/signal/routes.rs:217,304` — route-cache pruning uses whole-map `retain` on hot paths; stale cleanup is O(all cached routes).
- `OPT-08` Medium — `src/components/auth/pairing.rs:82,246` — auto-share + auto-pair kick heavy crypto/DHT work from validation effects instead of explicit submit/debounced attempts (performance/UX concern; no correctness or security bypass).
- `OPT-09` Medium — `src/veilid/store.rs:84` — `routing_context()` takes async `Mutex` on every DHT op instead of locking only on init/reset. *[V4 correction: downgraded from High. Fast path is just lock → clone Arc → unlock, which is cheap. `OnceLock`/`OnceCell` would eliminate lock entirely.]*
- `OPT-10` Medium — `src/veilid/table_store.rs:116` — one global `TABLE_OPEN_LOCK` serializes unrelated table opens app-wide. *[V4 correction: downgraded from High. Only cold-path (cache miss) acquires this lock; after warmup, cache-hit fast path via `RwLock` read bypasses it.]*
- `OPT-11` High — `src/compression/codec.rs:200,230,312`, `src/veilid/store.rs:44` — zstd compressor/decompressor contexts rebuilt per call across local + DHT storage paths.
- `OPT-12` Medium — `src/storage/store_trait.rs:184` — `pull_and_merge()` always rebuilds/stores column 1 from column 0 before merge, even when automerge column already current.
- `OPT-13` Medium — `src/storage/snapshots.rs:180,212,326-383` — snapshot index updates are unlocked read-modify-write; compaction needlessly unpacks snapshot bytes before rebuilding; and both `enforce_hard_cap` and `prune_entries` remove index entries *before* confirming blob deletion, permanently orphaning blobs on failed deletes (see `SNAP-01`).
- `OPT-14` Low/Medium — `src/user/store.rs:158,341`, `src/sync/pending_ops/mod.rs:386,392` — manual CRDT model registries, repeated device wrap-key TableDB reads, infallible count APIs add avoidable drift/overhead.
- `OPT-15` High — `src/chat/storage/crud.rs:52-53` — `save_with_key` clones the *entire* `LocalConversation` (manifest + roster + key-ring + all messages) before passing to `spawn_blocking`; combined with `OPT-04`'s `as_message_page()` clone inside pack, every save allocates two full message-vector copies.
- `OPT-16` Medium — `src/veilid/store.rs:44-69`, `src/compression/codec.rs:220-245` — `compress_and_encrypt` hand-rolls dictionary fetch, compressor creation, and header assembly that duplicates `codec::compress`; when OPT-11's zstd pooling lands in `codec.rs`, the encrypted DHT write path will still bypass the pool unless this duplication is removed first.
- `OPT-17` Low/Medium — `src/components/features/chat/chat_list.rs:68-72,122-133` — O(n) fold over `CONVERSATION_META` entries inside `use_memo`, plus fresh `HashMap` rebuild; any single-conversation metadata update rerenders the full chat list. *[V4 correction: downgraded from Medium. Fold is inside `use_memo`, so it fires per-signal-change not per-render. Still worth fixing but less urgent.]*
- `OPT-18` High — `src/components/overlays/activity_modal.rs:28-99` — modal subscribes to 7 global signals (`SYNC_STATUS`, `NETWORK_STATUS`, `UPGRADE_STATUS`, `TRAINING_STATUS`, `HYDRATION_STATUS`, `BACKGROUND_ERRORS`, `SHOW_ACTIVITY_MODAL`) and schedules dirty-checks on every signal change even while invisible; `SYNC_STATUS` fires per queue-drain op, making this the most-connected hidden subscriber in the app.
- `OPT-19` Medium — `src/sync/queue.rs:42-48,277-287`, `src/sync/pending_ops/mod.rs:243,276` — `refresh_sync_status()` fires once per op in `pending_ops::remove/move_to_dead_letter/retry/dismiss` *and* again in `ProcessingGuard::drop`; for a 10-op drain this produces 20+ signal writes; the guard-drop is already the correct coalesced call site — the per-op calls should be removed, not throttled.
- `OPT-20` Low/Medium — `src/veilid/store.rs:142,159,180,195,218,234` — every DHT read/write clones the `RecordKey` (32-byte heap allocation); high-member-count conversation hydration does 16+ redundant clones per session.
- `COMP-01` High — `src/compression/codec.rs:220-245`, `src/veilid/store.rs:44-69` — current dictionary version header and dictionary bytes are read from separate sources without one atomic snapshot; a concurrent dict swap can compress with one dict and frame with another version.
- `REF-01` High — `src/components/auth/login_signup.rs`, `src/components/auth/pairing.rs`, `src/components/auth/pairing/flow.rs`, `src/components/auth/pin_gate.rs` — four separate "capture inputs → spawn async → re-check staleness → mutate state" scaffolds with divergent generation/guard logic; Tasks 5/6 fix per-screen bugs but the repeated scaffold is the root cause.
- `REF-02` High — `src/platform/deep_link.rs`, `src/main.rs`, `src/router/nav_layout.rs`, `src/components/auth/pairing.rs` — deep-link ownership is split across startup, auth router, nav layout, and pairing; multiple consumers coordinate through a shared global mutex slot with no single authoritative dispatcher.
- `REF-03` Medium — `src/compression/codec.rs`, `src/veilid/store.rs`, `src/veilid/table_store.rs` — `CompressionDomain::Plain` uses the same version-framed codec path as structured data, reading `current_version()` and prepending a dictionary-version header that plain decompression ignores; plain and structured framing APIs should be split.
- `REF-04` Medium — `src/chat/record/hydration.rs` — `collect_sorted_messages` sorts head-page messages, then appends archive messages, then the caller sorts globally; `load_archive_chain` also sorts per archive record; net result is 3+ redundant sort passes per hydration; one sort at the end of the full collection pipeline suffices.
- `REF-05` Medium — `src/user/store.rs`, `src/user/auth.rs`, `src/user/password.rs` — device-wrap-key lifetime and invalidation are implicit; `get_or_create_device_key()` re-enters storage on every call with no defined session-scope owner or invalidation boundary; Task 13 says "cache if safe" without defining the contract.

## Execution Tracks

### Task 1: Harden Pending-Operation Identity and Dedup Semantics

**Files:**
- Modify: `src/sync/pending_ops/mod.rs`
- Modify: `src/sync/queue.rs`
- Review: `src/sync/queue_policy.rs`
- Review docs: `docs/sync-pipeline.md`, `README.md`, `AGENTS.md`

**Covers:** `SYNC-01`, `SYNC-02`, `SYNC-03`, `SYNC-04`, `SYNC-09`, `SYNC-10`

- [x] Give each enqueue a fresh op identity/version. Stale run must never delete/mutate newer row *or* execute stale DHT side effects.
- [x] **V4 critical addition:** Add `is_current`/version check to `handle_success` path — today `handle_success` has NO currentness check (unlike `handle_failure`), and ID reuse in squash makes stale and current ops indistinguishable by ID alone. This is the direct root cause of SYNC-01.
- [x] Add a pre-dispatch currentness/version gate in the drain loop (`execute_lane`) so a replaced op short-circuits before `handler::dispatch()`.
- [x] Make dedup reservation/update atomic per dedup key.
- [x] Self-heal upgraded installs during `init_indexes()`: if old buggy builds left duplicate active/DLQ rows for one dedup key, deterministically keep newest owner and clean up stale rows/index entries.
- [x] Reject/merge DLQ retry if newer pending row already owns same dedup key; ensure the *full* pending entry (pending row, dedup mapping, and BTreeSet entry) for the displaced op is cleaned up, not just the dedup key mapping (see `SYNC-04`: `retry_from_dead_letter` lines 300-306 only removes `dedup_by_id` for the old id, leaving `pending_by_id[old_id]` and the `pending` BTreeSet entry behind).
- [x] Replace `force_forget` success fallback with durable completion handling so completed rows cannot replay after restart.
- [x] Run baseline native checks: `cargo check`; `cargo clippy -- -D warnings`; `dotenvx run -- ~/.cargo/bin/dx build --platform macos`
- [x] Manual verify: enqueue same squashable op twice mid-flight; stale op never reaches handler dispatch; stale success/failure never touch replacement; restart with intentionally duplicated old-format rows and confirm self-heal; DLQ retry never overwrites newer pending state.
- [x] Update queue docs if identity/dedup/DLQ semantics changed.
- [x] Suggested commit: `fix(sync): harden pending op replacement semantics`

### Task 2: Make DHT Change Delivery and Watchers Lossless Enough for Recovery

**Files:**
- Modify: `src/veilid/change_dispatcher.rs`
- Modify: `src/chat/watcher.rs`
- Modify: `src/chat/record/hydration.rs`
- Modify: `src/chat/signal/dispatch.rs`
- Modify: `src/chat/signal/wire.rs`
- Modify: `src/chat/message_send_flow.rs`
- Modify: `src/chat/invite.rs`
- Review: `src/chat/manager.rs`
- Review: `src/chat/watch_lifecycle.rs`
- Review docs: `docs/watch-system.md`, `docs/peer-signaling.md`, `README.md`, `AGENTS.md`

**Covers:** `SYNC-05`, `SYNC-06`, `SYNC-07`, `SYNC-08`, `CHAT-06`, `CHAT-08`, `CHAT-09`, `CHAT-11`, `DATA-03`, `CONC-12`

- [x] Replace lossy dispatcher overflow with a **nonblocking** dirty-key coalescing and overflow-triggered forced-resync path that preserves eventual correctness **without** blocking ingress/callback threads or introducing unbounded buffering. This task assumes Task 7 has already fixed the upstream Veilid update ingress drop path; do not claim end-to-end recovery until both layers land.
- [x] Extend watcher handling to cover manifest, roster, key-ring, feed-meta, and archive-relevant subkeys; keep live watch handling incremental (reload only touched subkeys/metadata), and hand off archive backfill to targeted lazy/background hydration instead of full-history reads on every change.
- [x] Re-check session currency after awaited DHT work and before local-store/signal writes.
- [x] Validate watcher-loaded message senders by roster `identity_key`, not `username` / display field, before merging remote pages (`DATA-03`).
- [x] Guard watch teardown / lifecycle cleanup with session currency so stale unwatch work cannot hit the next session after logout/account switch (`CONC-12`).
- [x] Upgrade peer-signal auth model so every conversation-scoped signal can prove/derive sender identity. Today `Typing` / `StopTyping` carry `sender_identity`, but `ReadUpTo` / `NewData` do not; Task 2 must add wire support or a trusted route→identity derivation path before claiming roster-authenticated signals.
- [x] Authenticate incoming chat signals against roster membership + sender identity before mutating read/typing/delivery state. For `NewData`, also bind `member_subkey` to the sender's roster slot so one valid member cannot spoof another member's feed subkey.
- [x] Fix hydration progress so malformed keys are excluded from total or counted failed immediately.
- [x] If signal wire format changes, keep a clearly documented mixed-version compatibility window or explicitly gate old/new-device interoperability for this release.
- [x] Run baseline native checks.
- [x] Manual verify: flood DHT changes; rotate archives across devices; logout during watcher fetch; inject non-member signal; verify mixed-version signal handling if schema changed; hydrate with malformed key.
- [x] Update watch/signal docs if overflow/subkey handling changes.
- [x] Suggested commit: `fix(chat): complete watcher and signal recovery paths`

### Task 3: Repair Invite Acceptance, Persistence, and Hydration Ordering

**Files:**
- Modify: `src/chat/invite.rs`
- Modify: `src/chat/record/hydration.rs`
- Modify: `src/chat/storage/` (or owning persistence module if pending invites become durable)
- Modify: `src/session/phase.rs` (if invite state becomes session-cleared/account-scoped)
- Review: `src/components/features/chat/` invite-related UI surfaces
- Review docs: `docs/peer-signaling.md`, `docs/dht-architecture.md`, `README.md`, `AGENTS.md`

**Covers:** `CHAT-01`, `CHAT-02`, `CHAT-03`, `CHAT-04`, `AUTH-09`, `ERR-08`, `ERR-17`, `DATA-04`

- [x] Hydrate recipient feed state before any `ConvFeedSync` enqueue can write defaults back to DHT.
- [x] Load enough history for newly accepted conversations to open correctly without turning invite acceptance into an O(history) hot path: fetch current head pages immediately, then backfill archive-chain history through a minimal bounded background hydrator introduced in this task (or re-used from Task 2 if it already landed).
- [x] Keep pending invite until `process_invite` succeeds, or restore on failure.
- [x] Persist pending invites across restart/logout and reload on session restore.
- [x] Make pending invites account-scoped/session-safe: logout/account switch must not expose prior-user pending invites.
- [x] Make partial invite acceptance retry-safe: if key-ring/conv-key local writes happen before later steps fail, either reuse that partial state on retry or roll it back intentionally instead of leaving hidden half-hydrated local state.
- [x] If an invite arrives before `UserCtx` / session state is ready, retain or re-queue it instead of returning `Ok(())` and silently dropping it (`ERR-17`).
- [x] Surface archive-index decode failures during hydration/invite acceptance as background errors or failed hydration state; do not silently replace corrupted indexes with `ArchiveIndex::default()` (`ERR-08`).
- [x] Treat missing-self roster/feed-meta resolution during hydration as an explicit warning/failure path, not silent `None` (`DATA-04`).
- [x] Run baseline native checks.
- [x] Manual verify: accept same invite on second device with existing history; fail invite processing midway and retry; logout/login across two users and confirm invite isolation; restart with pending invite; open accepted conversation and see history immediately.
- [x] Update invite/hydration docs if acceptance semantics/persistence changed.
- [x] Suggested commit: `fix(chat): make invite acceptance durable and hydrated`

### Task 4: Repair Chat Send, Undo, and Route-Entry Behavior

**Files:**
- Modify: `src/chat/message_send_flow.rs`
- Modify: `src/chat/chat_helpers.rs`
- Modify: `src/router/nav_layout.rs`
- Modify: `src/router/helpers.rs`
- Modify: `src/components/features/chat/chat_list.rs`
- Modify: `src/components/features/chat/conversation_view.rs`
- Review docs: `README.md`, `AGENTS.md`

**Covers:** `CHAT-05`, `CHAT-07`, `CHAT-10`, `ROUTE-01`, `ROUTE-02`

- [x] Validate roster membership before optimistic send, or add explicit rollback on every early-return path — specifically: add `rollback_optimistic_message` call on the roster-check early-return at `message_send_flow.rs:438`, matching the existing pattern at line 444 (`CHAT-10`).
- [x] Make add-contact undo delete provisional local conversation state and cancel tied bootstrap/invite work.
- [x] Restrict last-route restore to bare-startup/default-route cases so explicit deep links/bookmarks win.
- [x] Replace raw chat anchors with router-aware navigation so chat transitions do not full reload.
- [x] Replace nav-persistence write in `src/router/helpers.rs:26-57` with the existing sync-mutate infrastructure rather than a separate store path (`RD-GPT-48`).
- [x] Run baseline native checks + web build.
- [x] Manual verify: send after roster removal; add contact then undo before queue drain; open bookmarked `/chat/<id>`; navigate chat list <-> conversation without reload.
- [x] Update route/navigation docs if restore semantics changed.
- [x] Suggested commit: `fix(chat): preserve route intent and undo semantics`

### Task 5: Fix Auth and Pairing Stale-Result Handling

**Files:**
- Modify: `src/components/auth/login_signup.rs`
- Modify: `src/components/auth/pairing.rs`
- Modify: `src/components/auth/pairing/flow.rs`
- Modify: `src/user/auth.rs`
- Modify: `src/user/pairing.rs`
- Review docs: `README.md`, `AGENTS.md`

**Covers:** `AUTH-01`, `AUTH-02`, `AUTH-03`, `AUTH-06`, `AUTH-07`, `OPT-08`, `REF-01`, `REF-05`

- [x] **Preferred early refactor, not a hard prerequisite:** extract a shared auth-attempt controller/hook (`REF-01`) that owns snapshot capture, generation tokens, duplicate-attempt suppression, supersession, and post-await stale-result rejection; use this shared infrastructure in `login_signup` and pairing share/pair flows. If a smaller stale-result fix lands first in one screen, keep the contract compatible so this consolidation can follow immediately. Do **not** pull `PinGate` into this task; Task 6 owns its similar-but-distinct second-factor flow.
- [x] Re-check generation + current input snapshot after awaited credential checks before mutating auth state.
- [x] Re-check current pairing attempt after awaited pairing work before surfacing success/error.
- [x] Re-check current share-generation attempt after awaited `generate_share()` before surfacing wrong-password/error/QR state.
- [x] Move remember-me, last-active, admission side effects to explicit successful finalization only.
- [x] Move auto-share/auto-pair behind explicit submit or debounced attempt tokens so validation effects do not repeatedly fire heavy crypto/DHT work.
- [x] New attempt must supersede old attempt immediately; editing inputs should not leave the UI blocked behind an earlier in-flight validation future.
- [x] Reuse existing local `account_id` when pairing identity already on device, or block duplicate pairing with clear recovery UX.
- [x] Define device-wrap-key lifetime contract (`REF-05`): specify owner, invalidation boundary, and allowed callers here, but defer the actual low-level provider/cache implementation in `user/store.rs` to Task 13 so the contract lands before the storage rewrite.
- [x] Run baseline native checks.
- [x] Manual verify: rapid auth input changes; rapid pair payload/PIN/password changes; rapid share-password edits; edit/share pairing inputs without submit; confirm remember-me/last-active mutate only on final success; re-pair same identity without orphaning local data.
- [x] Update docs if pairing identity reuse behavior changed.
- [x] Suggested commit: `fix(auth): discard stale auth and pairing results`

### Task 6: Make PIN Gate and Session Failure Paths Recoverable

**Files:**
- Modify: `src/components/auth/pin_gate.rs`
- Modify: `src/components/settings/security/pin_change.rs`
- Modify: `src/user/password.rs`
- Modify: `src/user/store.rs` or owning PIN-attempt persistence module if cooldown timestamp becomes durable
- Modify: `src/sync/pending_ops/` (or owning account-delete cleanup hook if deleted-account queue rows are purged there)
- Modify: `src/storage/snapshots.rs` (if snapshot rows are deleted through a shared account-cleanup helper)
- Modify: `src/session/phase.rs`
- Modify: `src/components/overlays/deep_link_toast.rs` (or expose reset helper)
- Modify: `src/storage/hydration_status.rs` (or expose reset helper)
- Modify: `src/chat/invite.rs` (or expose reset helper)
- Review docs: `README.md`, `AGENTS.md`

**Covers:** `AUTH-04`, `AUTH-05`, `AUTH-08`, `AUTH-09`, `ACC-01`

- [x] Persist lockout timing, or derive it from durable attempt metadata, so remount/restart cannot bypass cooldown.
- [x] Stop mapping PIN-attempt counter read failures to max-attempt lockout; show recoverable error instead of wiping session.
- [x] Reserve wipe behavior for true max-attempt exhaustion only.
- [x] Audit every `verify_pin()` caller (`PinGate`, `PinChange`, and any security-setting flows) so wrong PIN, real lockout, and storage failure surface as distinct outcomes.
- [x] Extend `clear_session()` to clear user-scoped globals (`PENDING_INVITES`, deep-link toast, hydration status`) or move those states behind account-scoped owners so logout/account switch cannot leak prior-user UI state.
- [x] Extract one owner helper for user-scoped UI reset (for example `clear_user_scoped_ui_state()`), and route logout/account-switch cleanup through it instead of hand-maintaining scattered resets.
- [x] Extend deleted-account cleanup so wiping an account also removes deleted-account `oo_pending_ops` / `oo_dead_letters` rows, snapshot rows in `oo_snapshots`, and device rows in `oo_device`; deleted-account work must not continue draining after local wipe (`ACC-01`).
- [x] Run baseline native checks.
- [x] Manual verify: hit lockout then restart/remount; simulate broken PIN-attempt read; exceed real max attempts; open security settings while locked out; logout/login across users and confirm no stale invite/toast/hydration UI remains.
- [x] Update docs if PIN lockout persistence rules or session-reset semantics changed.
- [x] Suggested commit: `fix(auth): persist pin lockout and recover storage errors`

### Task 7: Keep App Reachable on Startup and Make Deep Links Real

> **V4 structural note:** This task spans 17 files across Rust, Astro, and platform config. Recommended split into 7A/7B/7C for parallel execution. Production secrets (Team ID, signing certs) create external blocking dependencies — isolate them in 7C.

#### Task 7A: Fix Startup Reliability and Veilid Update Ingress

**Files:**
- Modify: `src/veilid/core/api.rs`
- Modify: `src/veilid/core/updates.rs`
- Modify: `src/main.rs`
- Modify: `src/veilid/config.rs`
- Review docs: `README.md`, `AGENTS.md`

**Covers:** `LAND-01`, `STARTUP-01`, `STARTUP-02`, `PLAT-05`

- [x] Fix `STARTUP-01`: install `UPDATE_SENDER` before `api_startup` can emit updates. `change_dispatcher::init()` already runs before `spawn(process_updates(...))` today; the real race is sender installation inside `process_updates`, so fix that ordering instead of reworking dispatcher init unnecessarily.
- [x] Fix `STARTUP-02`: replace one-size-fits-all lossy `UPDATE_SENDER.try_send` with a **per-event-class ingress policy** that keeps the callback path nonblocking: deliver loss-sensitive events through bounded worker paths, coalesce latest-state events only where proven safe, and route `ValueChange` through dirty-key coalescing + forced resync instead of a single global lossless queue.
- [x] Replace startup hard-return with rendered recovery/error state so users can see + retry init failures.
- [x] Use platform-appropriate app-support/documents directories for Veilid base-dir selection on iOS/Android; do not rely on `HOME` or `./.veilid` fallback (`PLAT-05`).
- [x] Run baseline native checks.
- [x] Manual verify: simulate Veilid init failure; saturate update ingress without losing route/app_message/value-change recovery.
- [x] Suggested commit: `fix(platform): fix startup reliability and update ingress`

#### Task 7B: Deep-Link Ownership and URL Migration

**Files:**
- Modify: `src/router/nav_layout.rs`
- Modify: `src/components/auth/pairing.rs`
- Modify: `src/components/overlays/deep_link_toast.rs`
- Modify: `src/platform/deep_link.rs`
- Modify: `src/platform/share_urls.rs`
- Modify: `src/chat/chat_helpers.rs`
- Modify: `src/user/pairing_crypto.rs`
- Modify: `landing/src/pages/index.astro`
- Modify: `landing/README.md`
- Modify: `landing/src/pages/privacy/index.astro`
- Review docs: `README.md`, `AGENTS.md`

**Covers:** `LAND-04`, `REF-02`, `RD-GPT-34`

- [x] Unify deep-link ownership (`REF-02`): replace the split `has/take/refresh` API across startup/auth-router/nav-layout/pairing with one typed deep-link dispatcher/hook with explicit single-owner consumption semantics. Update all active consumers in this task (`main.rs`, `nav_layout.rs`, `components/auth/pairing.rs`, and `platform/deep_link.rs`) so the ownership split is actually removed.
- [x] Move share URL + parser stack to real universal-link/app-link paths end-to-end: `share_urls.rs`, landing page router, `platform/deep_link.rs`, `chat_helpers::parse_contact_input`, and `user::pairing_crypto::extract_pairing_payload` must all accept the new format. URL-encode path segments where needed.
- [x] Extract one shared token/URL extraction helper for pasted share text so contact + pairing parsers do not maintain divergent URL sniffing logic during the migration.
- [x] Keep legacy fragment links readable during rollout, or explicitly document a hard cutover and QR/share invalidation window.
- [x] Update landing docs/privacy copy alongside the URL migration so `landing/README.md` and `landing/src/pages/privacy/index.astro` do not keep claiming fragment-only behavior after path-based links ship.
- [x] Replace disabled-store-button dead end with real store/download links or accurate not-yet-available messaging.
- [x] Tag deep-link-toast dismiss timers with a generation token so a stale timer cannot close a newer toast (`RD-GPT-34`).
- [x] Run baseline native checks + web build.
- [x] Manual verify: open legacy fragment links and new path links; click landing fallback buttons.
- [x] Update docs for route/deep-link/share URL changes.
- [x] Suggested commit: `fix(platform): unify deep-link ownership and URL format`

#### Task 7C: Production Platform Config (External Blocker)

**Files:**
- Modify: `landing/public/.well-known/apple-app-site-association`
- Modify: `landing/public/.well-known/assetlinks.json`

**Covers:** `LAND-02`, `LAND-03`, `LAND-05`

> **External blocker:** These require production Apple Team ID and Android signing certificate fingerprints that may not be available in this workspace.
>
> **Status (2026-04-18):** Completed with clearly-marked release-blocker placeholders and docs describing the exact production values still required before ship.

- [x] Fill Android app-link fingerprints with real production signing certificate data, or if those production values are not available in this workspace, leave a clearly-marked release-blocker placeholder and document the exact external values needed before shipping.
- [x] Replace placeholder iOS `TEAMID.com.oo` with the real production Team ID + bundle identifier in AASA, or if those production values are not available in this workspace, leave a clearly-marked release-blocker placeholder and document the exact external values needed before shipping.
- [x] Fix AASA path patterns to use URL paths instead of fragments (`/#c/*` → `/c/*`).
- [x] Suggested commit: `fix(landing): update platform association files`

### Task 8: Clean Up Misleading UI, Accessibility, and Policy Copy

**Files:**
- Modify: `src/components/overlays/activity_modal.rs`
- Modify: `src/components/features/chat/add_contact.rs`
- Modify: `src/components/features/chat/chat_list.rs`
- Modify: `src/components/overlays/activity_bar.rs`
- Modify: `src/components/settings/snapshots.rs`
- Modify: `src/components/settings/account.rs`
- Modify: `src/components/shared/` (new shared modal/dialog shell if extracted)
- Modify: `src/components/overlays/post_register/steps.rs`
- Modify: `src/components/settings/profile.rs`
- Modify: `src/components/settings/security/pin_change.rs`
- Modify: `src/components/settings/security/password_change.rs`
- Modify: `src/components/features/totp.rs`
- Modify: `src/user/validation.rs`
- Modify: `src/config.rs`
- Review docs: `docs/ui-conventions.md`, `README.md`, `AGENTS.md`

**Covers:** `UI-01`, `UI-02`, `UI-03`, `UI-04`, `UI-05`, `UI-06`, `UI-07`, `UI-08`, `OPT-17`, `RD-GPT-39`, `RD-GPT-40`

- [x] Add real modal/dialog semantics, focus handoff, Escape handling, focus return for activity + add-contact overlays.
- [x] Extract one shared modal/dialog primitive (backdrop, focus trap/return, Escape wiring, aria labeling) and reuse it across ActivityModal, AddContact, and existing account/snapshot confirmation dialogs wherever the overlap is real.
- [x] Split `AttachmentQuality::Unknown` from confirmed offline state; include dead-letter count in activity badge totals.
- [x] Remove or implement snapshot restore claims.
- [x] Align DOB policy text with validator, or tighten validator to intended 13+ rule.
- [x] Align PIN/password hints with real validators.
- [x] Re-verify the existing hidden-`ActivityModal` visibility gate while touching this area; keep the modal's hidden-state work limited to the truly always-live path, but do not add churny remediation here unless a remaining always-hidden subscription/resource path is still proven after measurement.
- [x] Memoize `ActivityBar`'s derived summary so signal changes that do not alter the visible summary do not rerender the full activity-bar tree (`RD-GPT-40`).
- [x] Fix `OPT-17`: Replace the per-render O(n) `CONVERSATION_META` fold in `chat_list.rs` with a dedicated **list-affecting** version token/counter bumped only when preview/unread/order-visible data changes; do **not** bump it for typing/read-only/meta-noise writes. The `conv_meta_lookup` HashMap is already memoized; preserve that and remove only the list-invalidating checksum/fold path.
- [x] Perf follow-up while touching this file set: replace the 1 Hz `use_resource` tick in `src/components/features/totp.rs:31-36` with an explicit interval/countdown hook that only runs while the component is mounted and visible enough to matter (`RD-GPT-39`).
- [x] Run baseline native checks + web build.
- [x] Manual verify: keyboard-only modal flow; connecting vs offline state; dead-letter badge total; onboarding/profile/security hints vs validation.
- [x] Update UI/policy docs if user-visible behavior or wording changed.
- [x] Suggested commit: `fix(ui): align overlays, status signals, and validation copy`

### Task 9: Make Build and Compression Bootstrap More Resilient

**Files:**
- Modify: `build.rs`
- Review: `src/compression/trainer.rs`
- Review docs: `docs/compression.md`, `README.md`, `AGENTS.md`

**Covers:** `BUILD-01`

- [x] Guard dictionary training against empty/comment-only/whitespace-only sample sets and fall back to cached/default behavior instead of failing build.
- [x] Ensure build output says when training was skipped and why.
- [x] Run baseline native checks.
- [x] Manual verify: build with normal sample corpus; build with empty/comment-only sample corpus.
- [x] Update compression docs if bootstrap/training fallback behavior changed.
- [x] Suggested commit: `fix(build): tolerate empty compression samples`

### Task 10: Cut Queue and Chat Hot-Path Overhead

**Files:**
- Modify: `src/sync/pending_ops/mod.rs`
- Modify: `src/sync/queue.rs`
- Modify: `src/storage/sync_status.rs`
- Modify: `src/chat/signal/routes.rs`
- Modify: `src/chat/record/hydration.rs`
- Modify: `src/chat/record/feed_sync.rs`
- Modify: `src/chat/message_send_flow.rs`
- Modify: `src/chat/watcher.rs`
- Modify: `src/chat/typing_flow.rs`
- Modify: `src/chat/watch_lifecycle.rs`
- Modify: `src/chat/storage/mod.rs`
- Modify: `src/chat/storage/codec.rs`
- Modify: `src/chat/storage/crud.rs`
- Modify: `src/chat/models/feed.rs`
- Review: `src/chat/invite.rs`
- Review: `src/chat/manager.rs`
- Review: `src/session/phase.rs`
- Review docs: `docs/sync-pipeline.md`, `docs/watch-system.md`, `docs/peer-signaling.md`, `README.md`, `AGENTS.md`

**Covers:** `OPT-01`, `OPT-02`, `OPT-03`, `OPT-04`, `OPT-05`, `OPT-06`, `OPT-07`, `OPT-15`, `OPT-19`, `FEED-02`, `REF-04`, `DATA-07`

> **V4 scope correction:** `FEED-01` and `CONC-25` removed (verified as false positives — pointer and feed_meta are not persisted before data/close).

- [x] Fix `OPT-19` / `OPT-02` concretely: remove per-op `refresh_sync_status()` calls from queue-drain bookkeeping paths in `pending_ops::*`; keep the initial `process_queue()` start refresh plus the coalesced `ProcessingGuard::drop()` refresh, and leave direct refreshes only at truly user-triggered/manual mutation entry points that are not followed by the guard. Do not add throttling on top of the existing double-fire.
- [x] **Before adding parallelism**: merge the duplicated record-open path in `hydration.rs:57-141` into one shared `with_record` session (`RD-GPT-13`); parallelizing duplicated record-open calls multiplies the duplication under concurrent load rather than eliminating it.
- [x] Make signal route fanout bounded-concurrent, reuse shared payload buffers, replace whole-map prune passes with lazy/per-identity expiry where possible.
- [x] Parallelize per-conversation hydration/archive reads with **one shared bounded-concurrency budget** across the hydration tree while preserving deterministic merge order; avoid nested fan-out that multiplies DHT record opens/reads on top of the existing outer conversation parallelism.
- [x] Fix message-save clone chain (`OPT-04` + `OPT-15`): accept `LocalConversation` by value in `save`/`save_for_account` public APIs (propagate ownership through `merge_under_lock` + send flow) to eliminate the `save_with_key` → `.clone()` hop at `crud.rs:53`; also remove `as_message_page()` full-clone inside pack by packing from borrowed data or mutating the in-memory page directly. Both clones are on the same hot save path and must be fixed together.
- [x] Keep always-sorted message invariant and replace `String` dedup-key allocation with cheaper id/fallback tuple tracking (`REF-04`: build one unsorted pipeline and sort once at end of hydration, removing the three redundant sort passes in `collect_sorted_messages` and `load_archive_chain`).
- [x] Keep `MessagePage.page_seq_end` monotonic on inserts/merges; out-of-order inserts must not shrink/archive-corrupt seq ranges used by hydration (`DATA-07`).
- [x] Extract one shared bounded-concurrency helper for queue, hydration, watch/signal fanout.
- [x] Extract one domain-owned `CONVERSATION_META` mutation/reset API and migrate watcher/signal/typing/watch-lifecycle call sites to it so timestamps, typing state, read markers, and resets stop drifting across ad hoc `with_mut` blocks.
- [x] Fix `FEED-02`: archive allocation must be idempotent for first-overflow creation. Write first page/index to the target DFLT before publishing local/DHT pointers to it; on retry, detect and reuse the already-created empty/partial archive instead of minting another orphan. *[V4: FEED-01 removed — pointer is not written before data. Only FEED-02 (non-idempotent allocation) is real.]*
- [x] Run baseline native checks.
- [x] Manual verify: stress queue enqueue/retry; signal multi-device peer; hydrate large archive history; force archive-write failure on first-overflow and rollover paths; send/receive messages repeatedly.
- [x] Update sync/watch/signal docs if fanout, hydration, or status-refresh semantics changed.
- [x] Suggested commit: `perf(chat): cut hot-path fanout and clone churn`

### Task 11: Remove Shared Storage and Compression Contention

**Files:**
- Modify: `src/veilid/store.rs`
- Modify: `src/veilid/table_store.rs`
- Modify: `src/compression/codec.rs`
- Modify: `src/storage/store_trait.rs`
- Review docs: `docs/compression.md`, `README.md`, `AGENTS.md`

**Covers:** `OPT-09`, `OPT-10`, `OPT-11`, `OPT-12`, `OPT-16`, `OPT-20`, `COMP-01`, `REF-03`

> **V4 scope correction:** `CONC-17` removed (verified false positive — counter decrements via `fetch_update`). `OPT-09` downgraded to Medium (fast path is just Arc clone). `OPT-10` downgraded to Medium (cold path only after cache warmup).

- [x] **Prerequisite first** (`RD-OPUS-01` / `OPT-16`): merge `compress_and_encrypt` in `store.rs` into `codec::compress` (extract a sync `compress_blocking` helper) so both the plain DHT write path and local store path share one implementation before pooling is added. Without this, OPT-11's zstd pool will only cover the codec path and every encrypted DHT write will still create a fresh compressor.
- [x] Fix `COMP-01` first inside that shared path: take one atomic structured-compression snapshot `(dict_version, dict_bytes)` per operation so the frame header and compressor dictionary can never disagree during a concurrent dictionary swap.
- [x] Split plain vs structured codec framing APIs (`REF-03`): `CompressionDomain::Plain` should not read `current_version()` or prepend a dictionary-version header; only structured domains need versioned framing.
- [x] Replace per-op `routing_context()` mutex acquisition with read-fast cache + init/reset-only lock path.
- [x] Accept `RecordKey` by value in DHT store/load APIs or pass by reference where the Veilid API allows it, eliminating 16+ per-hydration heap clones (`OPT-20`).
- [x] Narrow table-open serialization from one global `TABLE_OPEN_LOCK` to per-table/per-column-count init.
- [x] Pool/reuse zstd compressor/decompressor contexts by domain + dictionary version using sharded or task-local reuse; avoid introducing a single global pool lock that would just move contention from allocation to synchronization.
- [x] Track whether column 1 is already current via a cheap persisted currentness token / revision marker (not full snapshot hashing on every merge) so `pull_and_merge()` can skip rebuild/store/compaction when no refresh is needed (`OPT-12`). As part of this task, define where that marker lives (snapshot envelope, extra metadata storage, or another column) before implementing it.
- [x] Run baseline native checks.
- [x] Manual verify: cold start/reconnect with many tables; rotate dictionary version while writes are in flight and confirm no version/header mismatch; bulk DHT read/write; pair/login/sync flows while watching compression-path allocation churn.
- [x] Update compression/storage docs if cache or column-currentness invariants changed.
- [x] Suggested commit: `perf(storage): remove shared lock and codec contention`

### Task 12: Serialize Snapshot Maintenance and Remove Redundant Rebuilds

**Files:**
- Modify: `src/storage/snapshots.rs`
- Review: `src/components/settings/snapshots.rs`
- Review docs: `README.md`, `AGENTS.md`

**Covers:** `OPT-13`, `SNAP-01`

- [x] Fix `SNAP-01`: in both `enforce_hard_cap` and `prune_entries`, only remove the index entry *after* `table_store::delete` succeeds; if delete fails, keep the index entry and surface a warning; save the updated index only after all successful deletes.
- [x] Serialize snapshot index read-modify-write per `(model, account)` or add transactional helper so manual snapshot, retention, auto-compaction cannot race.
- [x] Compact from already-available logical value when possible instead of unpacking snapshot bytes just to rebuild fresh reconciled doc.
- [x] Run baseline native checks.
- [x] Manual verify: trigger manual snapshot during auto-compaction/retention; compact large snapshot history and confirm same snapshot/index output with no blob leaks and no behavior regressions. If you want to claim fewer decode/reconcile cycles, add temporary instrumentation/logging in scope and verify against that evidence.
- [x] Update docs if snapshot retention/compaction behavior changed.
- [x] Suggested commit: `fix(storage): serialize snapshot index maintenance`

### Task 13: Simplify Registry and Count APIs

**Files:**
- Modify: `src/user/store.rs`
- Modify: `src/sync/pending_ops/mod.rs`
- Modify: `src/storage/sync_status.rs`
- Review: `src/sync/init.rs`
- Review docs: `README.md`, `AGENTS.md`

**Covers:** `OPT-14`, `REF-05`

> **Split note:** CRDT registry ownership, device-wrap-key lifetime (`REF-05`), and pending-count infallibility touch different subsystems with different prerequisites. If scope is large, split into subtasks: (1) CRDT registry consolidation, (2) device-wrap-key session-scoped provider (coordinate with Task 5/6 `REF-05` work), (3) infallible count API cleanup.

- [x] Derive CRDT model ids from one source instead of parallel hard-coded registry tables.
- [x] Implement the session-scoped device-wrap-key provider defined in Task 5/6 (`REF-05`): after the auth layer establishes the owner/lifetime contract, cache the key for the session rather than re-entering storage on every call.
- [x] Make pending/dead-letter count helpers return plain `u32` if no fallible path remains; update `storage::sync_status` and all call sites in the same task so the public contract and its consumers stay aligned.
- [x] Run baseline native checks.
- [x] Manual verify: account save/load, password change, remember-me flows with cached wrap key; pending/dead-letter counts across queue/modal/retry screens.
- [x] Update docs if registry ownership or device-wrap-key lifetime semantics changed.
- [x] Suggested commit: `refactor(storage): simplify registries and count APIs`

## Parallel Execution Plan

### Hard dependency lanes

- **Lane A — Queue core:** `Task 1 -> Task 10 (queue slice) -> Task 13 (count/API slice)`
- **Lane B — Chat correctness:** `Task 2 -> Task 3 -> Task 4 -> Task 10 (chat slice)`
- **Lane C — Auth/session:** `Task 5 -> Task 6 -> Task 13 (device-wrap-key slice)`
- **Lane D — Platform/startup:** `Task 7A` (startup/Veilid); `Task 7B` (deep-links, after 7A for `main.rs` overlap); `Task 7C` (production config, external blocker — can land anytime); `Task 9` can run anytime because it is `build.rs`-isolated.
- **Lane E — Storage/compression:** `Task 11 -> Task 12`
- **Lane F — UI/status:** `Task 8` can split into `8A` (activity/accessibility/status/TOTP/copy) and `8B` (`chat_list.rs` slice after Task 4).

### Recommended wave schedule

> `2A/2B` and `8A/8B` are planning slices for parallel ownership, not extra numbered tasks. Merge as one PR or two PRs per task depending conflict pressure.

#### Wave 0 — open immediately in parallel worktrees

- **Worktree `queue-core`** → Task 1
- **Worktree `auth-pairing`** → Task 5
- **Worktree `startup-veilid`** → Task 7A
- **Worktree `build-bootstrap`** → Task 9
- **Worktree `platform-config`** → Task 7C (external blocker — placeholder if secrets unavailable)

#### Wave 1 — once Wave 0 owners confirm file isolation / merge gates

- **Worktree `chat-signals-a`** → Task 2A = dispatcher overflow + signal-schema/auth + send-side wire-emitter slice (`change_dispatcher.rs`, `chat/signal/*`, `message_send_flow.rs`, `invite.rs`) if kept out of `hydration.rs`
- **Worktree `chat-invites`** → Task 3 after Task 2A or after the Task 3 owner pulls in the minimal bounded invite-hydrator path needed for archive backfill
- **Worktree `ui-status-a`** → Task 8A = activity/accessibility/status/TOTP/copy slice, excluding `chat_list.rs`
- **Worktree `pin-session`** → Task 6 after Task 5 if the stale-attempt scaffold stays split; if Task 5 is broadened to include `PinGate`, merge the two into one owner instead of parallel worktrees.
- **Worktree `deep-links`** → Task 7B after Task 7A merges (shares `main.rs`, `nav_layout.rs`)

#### Wave 2 — correctness joins

- **Worktree `chat-signals-b`** → Task 2B = watcher/hydration slice before or alongside Task 3 only if the incremental hydrator path is what Task 3 will reuse; otherwise keep Task 3 behind the relevant hydration changes.
- **Worktree `chat-routing`** → Task 4 after Task 3 + Task 7B (`nav_layout.rs` overlap)
- **Worktree `ui-status-b`** → Task 8B (`chat_list.rs` meta-version slice) after Task 4

#### Wave 3 — hot-path/storage follow-ups

- **Worktree `chat-perf`** → Task 10 after Tasks 1, 2, 3, and 4 merge
- **Worktree `storage-codec`** → Task 11 after Task 7A merge (`veilid/core/*` overlap)
- **Worktree `snapshots-core`** → Task 12 after Task 8 settles snapshot UI promise/copy decision

#### Wave 4 — final cleanup/infrastructure

- **Worktree `registry-wrap-key`** → Task 13 after Tasks 1, 5, 6, and 11 merge

### File-conflict map for parallel owners

- `src/sync/pending_ops/mod.rs`, `src/sync/queue.rs` → Tasks **1 / 10 / 13**
- `src/chat/record/hydration.rs` → Tasks **2 / 3 / 10**
- `src/chat/invite.rs` → Tasks **3 / 10**
- `src/chat/message_send_flow.rs` → Tasks **4 / 10**
- `src/router/nav_layout.rs` → Tasks **4 / 7B**
- `src/components/auth/pairing.rs` → Tasks **5 / 7B**
- `src/components/features/chat/chat_list.rs` → Tasks **4 / 8**
- `src/components/settings/security/pin_change.rs` → Tasks **6 / 8**
- `src/session/phase.rs` → Tasks **3 / 6**
- `src/components/overlays/deep_link_toast.rs` → Tasks **6 / 7B**
- `src/user/store.rs` → Tasks **6 / 13**
- `src/veilid/core/api.rs`, `src/veilid/core/updates.rs` → Tasks **7A / 11**
- `src/storage/sync_status.rs` → Tasks **10 / 13**
- `src/components/settings/snapshots.rs` → Tasks **8 / 12**

### Merge rules for parallel lanes

- Do **not** start Task 10 before Tasks 1/2/3/4 merge; otherwise perf work will be rebased across correctness churn in the same files.
- Do **not** start Task 13's device-wrap-key/cache slice before Tasks 5/6 define lifetime + invalidation semantics.
- Do **not** let Task 11 regress Task 7A's sender-before-startup invariant; explicitly re-verify `UPDATE_SENDER` ordering after any Veilid-core refactor.
- Do **not** claim Task 2 restores end-to-end watch recovery unless Task 7A's upstream update-ingress loss path is fixed in the same branch or already merged.
- If Task 3 uses archive backfill on invite accept, either land the minimal bounded hydrator path inside Task 3 or wait for the required Task 2 hydration support; do not assume that helper exists.
- If Task 7B changes deep-link path format, Task 4 must rebase its route-intent checks on the new canonical URL forms before merge.
- If Task 8 keeps snapshot restore copy instead of implementing restore, Task 12 must not reintroduce UI language that promises restore.

## Review Notes for Whoever Executes This Plan

- Do not mix queue identity fixes with invite/hydration fixes in one commit.
- Land optimization follow-ups after overlapping correctness task unless optimization materially simplifies the fix.
- Prefer smallest correct patch per task; do not refactor unrelated modules.
- If Task 1 adds startup self-heal for legacy duplicate ops, make the repair idempotent and safe to rerun on every startup.
- If Task 1 keeps a "newest owner" during legacy queue self-heal, define an explicit deterministic tie-breaker for duplicate rows before implementation; do not assume current queue ids/sequence numbers are sufficient.
- If Task 2 changes `PeerSignal` wire format, land compatibility policy + docs in the same PR and explicitly verify mixed-version device behavior.
- Do **not** solve update/dispatcher loss by blocking callback threads or creating an unbounded global queue; prefer nonblocking coalescing + targeted resync / per-event-class policies.
- If Task 7 changes share/deep-link URL format, update builders + landing parser + app parser together; do not ship a partial stack.
- If Task 8 replaces the chat-list meta checksum, ensure the new token only tracks list-visible changes; typing/read-marker churn must not reload the full list.
- If Task 8 optimizes ActivityModal, verify the actual hidden-work path being removed; do not over-rotate on signals that are already behind the component's early-return gate.
- If a fix changes documented sync invariants, route behavior, deep-link format, or session-global ownership, update docs in same change.
- If a task reveals a broader root cause that subsumes a listed issue, close the duplicate in plan notes instead of layering redundant code.

## Rubber-Duck Optimization and Simplification Addendum (2026-04-17)

Extra parallel reviews:

- `domain-review-gpt` — 53 domain/UI/session/platform findings
- `infra-review-opus` — 37 infra/data findings; `RD-OPUS-17` + `RD-OPUS-34` = no action

Appendix = implementation backlog for tasks above, not second competing plan. If item overlaps a task above, fold into that task's acceptance criteria; do not open a separate refactor branch.

### Task 5 / Task 6 / Task 13 extensions (auth, user, and local-state cleanup)

- `RD-GPT-01` Medium — `src/user/record.rs:323-344` — parallelize `reencrypt_subkeys` with `tokio::try_join!` like identity-record creation already does.
- `RD-GPT-02` Medium — `src/user/identity_context.rs:83-102` — split `from_user` so parsed key/keypair can be reused when only session crypto is missing.
- `RD-GPT-04` Low — `src/user/auth.rs:162-177` — collapse repeated admission-state mapping into one helper.
- `RD-GPT-05` Medium — `src/user/session_crypto.rs:47-117` — add `read_map()` / `write_map()` helpers for poison-recovery boilerplate.
- `RD-GPT-06` Low — `src/user/store.rs:256-277` — loop over model column count instead of repeating per-model delete calls.
- `RD-GPT-07` Medium — `src/user/onboarding.rs:58-93` — reuse in-memory `user`; avoid extra reload/relogin when runtime restoration can proceed directly.
- `RD-GPT-08` Low — `src/user/validation.rs:121-125` — delete `validate_pairing_password`; call `validate_password` directly.
- `RD-GPT-09` Low — `src/user/crypto.rs:266-284` — centralize platform bool parsing behind one helper.
- `RD-GPT-11` Low — `src/user/pairing.rs:54-58` — use setters consistently so user invariants stay centralized.
- `RD-GPT-12` Low — `src/user/sync_ops.rs:53-63` — inline/remove single-use wrapper registration where possible.
- `RD-GPT-36` Medium — `src/components/auth/pin_gate.rs:81-92,101-113` — extract one helper for duplicated wipe/reset flow branches.
- `RD-GPT-59` Medium — `src/session/phase.rs`, `src/chat/invite.rs`, `src/components/overlays/deep_link_toast.rs`, `src/storage/hydration_status.rs` — centralize user-scoped UI reset behind one owner helper so logout/account switch does not rely on scattered manual clears.

### Task 10 extensions (chat hot-path, flow, and lifecycle simplification)

- `RD-GPT-13` High — `src/chat/record/hydration.rs:57-141` — merge hydration's duplicated record-open path into one `with_record` session.
- `RD-GPT-14` Medium — `src/chat/record/hydration.rs:32-39,145,163` — remove first hydration sort; sort once after archive/head-page merge.
- `RD-GPT-15` Medium — `src/chat/watcher.rs:62,231,258` — pass already-loaded `LocalConversation` into downstream handlers to avoid triple-load paths.
- `RD-GPT-16` Medium — `src/chat/storage/crud.rs:52-54` — pack/store directly from `&LocalConversation`, or remove borrowed API and require ownership consistently.
- `RD-GPT-17` Medium — `src/chat/message_send_flow.rs:62-119` — share native/WASM signal-fanout failure accounting behind one helper; keep `cfg` only around concurrency strategy.
- `RD-GPT-18` Medium — `src/chat/invite.rs:252-264` — reuse concurrent peer fanout path already used elsewhere instead of invite-specific loop.
- `RD-GPT-19` Medium — `src/chat/message_send_flow.rs:180-246` — return enum/result struct from send helpers instead of coordinating through many booleans + side effects.
- `RD-GPT-20` Medium — `src/chat/record/feed_sync.rs:89-200` — split archive-record rollover from actual archive-page writes.
- `RD-GPT-21` Medium — `src/chat/storage/codec.rs:250-316` — extract `unpack_sub_or_default`; use true defaults for empty submodel decode paths.
- `RD-GPT-22` Medium — `src/chat/typing_flow.rs:59-90` — read only active conversation entry or memoize `typing_at` by key instead of scanning broader state.
- `RD-GPT-23` Medium — `src/chat/watch_lifecycle.rs:14-29` — replace global watch-generation map with per-component/session-scoped generation tracking.
- `RD-GPT-24` Low — `src/chat/signal/dispatch.rs:56,72,114` — replace `Arc::<str>::from(conv_key.to_string().as_str())`-style conversions with `to_string().into()`.
- `RD-GPT-25` Low — `src/chat/watcher.rs:34-39` — return `Cow<'_, str>` for dedup keys so existing message IDs can be borrowed instead of cloned.
- `RD-GPT-26` Low — `src/chat/message_send_flow.rs:49-55` — encapsulate/upstream peer dedup instead of local `Vec` + `HashSet` pattern.
- `RD-GPT-27` Low — `src/chat/message_send_flow.rs:25,545` — store repeatedly-cloned peer identifiers as `Arc<str>` or similar shared string form.
- `RD-GPT-28` Low — `src/chat/signal/routes.rs:269-284` — replace manual stale-route removal loops with `retain`/partition-style cleanup.
- `RD-GPT-29` Low — `src/chat/chat_helpers.rs:364-373` — inline single-use `enqueue_invite_retry` wrapper.
- `RD-GPT-30` Low — `src/chat/chat_helpers.rs:153-155` — remove unreachable post-parse empty-input branch.
- `RD-GPT-31` Low — `src/chat/manager.rs:48-53` — avoid `entry(Arc::from(key))` allocation on updates by checking `get_mut` before insert.
- `RD-GPT-32` Low — `src/chat/record/bootstrap.rs:156-183` — wrap spawned byte buffers in `Arc<Vec<u8>>` instead of cloning owned buffers into multiple closures.
- `RD-GPT-33` Low — `src/chat/record/hydration.rs:292-293` — skip semaphore throttling on WASM or fall back to simpler sequential path there.
- `RD-GPT-60` Medium — `src/chat/watcher.rs`, `src/chat/signal/dispatch.rs`, `src/chat/typing_flow.rs`, `src/chat/watch_lifecycle.rs`, `src/session/phase.rs` — centralize `CONVERSATION_META` mutation/reset logic behind one domain helper/API instead of open-coded `with_mut` blocks.

### Task 7 / Task 8 / Task 13 extensions (router, UI, and platform simplification)

- `RD-GPT-34` High — `src/components/overlays/deep_link_toast.rs:23-32` — tag dismiss timers with generation/token so older timer cannot close newer toast.
- `RD-GPT-35` Medium — `src/components/shared/glitch_text.rs:7,38-41` — use `getrandom` / browser crypto for UI randomness instead of ad-hoc generation.
- `RD-GPT-38` Medium — `src/components/features/chat/chat_list.rs:257-310` — extract `PendingContactRow` + `ActiveContactRow` from nested list-loop branches.
- `RD-GPT-39` **High** (elevated) — `src/components/features/totp.rs:29-36,183` — `use_resource` contains an infinite `loop { sleep_ms(1000).await; … }` that runs continuously at 1Hz even when the TOTP component is offscreen; replace with an explicit interval/countdown hook that cancels when the component unmounts. See Task 8.
- `RD-GPT-40` High — `src/components/overlays/activity_bar.rs:50-72` — memoize derived summary so whole activity-bar tree does not rerender on every backing signal change.
- `RD-GPT-41` Medium — `src/components/overlays/activity_modal.rs:26-62` — gate async resource work on visibility so closed modals do not keep recomputing.
- `RD-GPT-42` Medium — `src/components/overlays/activity_panels.rs:142` — give background errors stable IDs; key by those instead of list index.
- `RD-GPT-43` Low — `src/components/auth/pairing.rs:207-208` — replace empty-string sentinel state with `Option<String>`.
- `RD-GPT-44` Low — `src/components/settings/snapshots.rs:120-161` — factor repeated snapshot-creation dispatch through one helper/trait/macro path.
- `RD-GPT-45` Low — `src/components/shared/theme_dropdown.rs:61-96` — drive dropdown from small static array instead of duplicating option markup.
- `RD-GPT-46` Low — `src/components/auth/pairing.rs:46-62` — inline `PairingFields` unless real reuse/state isolation is expected.
- `RD-GPT-48` High — `src/router/helpers.rs:26-57` — switch nav persistence to mutate-in-place flow using existing sync mutate infrastructure.
- `RD-GPT-49` Medium — `src/router/nav_layout.rs:321-347` — move deep-link side effects out of `use_resource` and into `use_effect` + `spawn`.
- `RD-GPT-50` Medium — `src/platform/share.rs:313` — return `ShareResult::Shared` from native share path instead of shaping success through booleans.
- `RD-GPT-51` Low — `src/platform/share.rs:229,272-275` — make `share_with_title` return `ShareResult` directly for API consistency.
- `RD-GPT-52` Medium — `src/platform/deep_link.rs:115-182` — extract `lock_pending_action()` to remove repeated poisoned-mutex recovery code.
- `RD-GPT-53` Medium — `src/platform/deep_link.rs:138-171` — replace repeated `take_*_action` branches with one private generic matcher/helper.
- `RD-GPT-54` Low — `src/platform/deep_link.rs:124-135` — read pending URL first, then take one lock and update atomically instead of split lock/read/write steps.
- `RD-GPT-56` Low — `src/platform/qr_scanner_linux.rs:63-75` — simplify YUYV-to-grayscale conversion with `chunks_exact(4)` producing two Y samples per chunk.
- `RD-GPT-57` Low — `src/main.rs:244-259 vs 128-133` — extract shared guarded-hydration helper used by both startup flows.
- `RD-GPT-58` Low — `src/router/nav_layout.rs:300-316` — move one-shot route restore out of reactive signal state and into startup/nonreactive flow.
- `RD-GPT-61` Medium — `src/components/overlays/activity_modal.rs`, `src/components/features/chat/add_contact.rs`, `src/components/settings/account.rs`, `src/components/settings/snapshots.rs`, `src/components/shared/` — extract shared modal/dialog shell so backdrop, Escape, focus trap/return, and aria wiring stop drifting across overlays.
- `RD-GPT-62` Medium — `src/chat/chat_helpers.rs`, `src/user/pairing_crypto.rs`, `landing/README.md`, `landing/src/pages/privacy/index.astro` — share pasted-token extraction logic for contact/pairing parsers and keep landing docs/privacy copy aligned with whichever deep-link URL format ships.

### Task 11 / Task 12 / Task 13 extensions (storage, compression, sync, and infrastructure simplification)

- `RD-OPUS-01` Medium — `src/veilid/store.rs` — deduplicate structured compression logic shared by `compress_and_encrypt` and `codec::compress`.
- `RD-OPUS-02` Medium — `src/veilid/store.rs` — collapse six DHT store/load variants behind parameterized internal helpers.
- `RD-OPUS-03` Medium — `src/veilid/store.rs` — stop copying decompressed `Bytes` into `Vec<u8>` on every DHT/table read path.
- `RD-OPUS-04` Medium — `src/veilid/store.rs` — replace per-call `routing_context()` locking with read-fast cached access + init/reset-only coordination.
- `RD-OPUS-05` Low/Medium — `src/sync/pending_ops/storage.rs` — unify pending/dead-letter load/store/delete helpers by column.
- `RD-OPUS-06` Medium — `src/sync/queue.rs`, `src/sync/pending_ops/mod.rs` — extract duplicated bounded-concurrency semaphore/countdown pattern into one shared helper.
- `RD-OPUS-07` Medium — `src/veilid/table_store.rs` — deprecate `table_store` free functions in favor of holding `Table` handles at call sites.
- `RD-OPUS-08` Low/Medium — `src/veilid/table_store.rs` — avoid cache-key allocation on hot-path `open_table` hits.
- `RD-OPUS-09` Medium — `src/sync/pending_ops/mod.rs` — fold duplicated enqueue dedup/index-update logic into one `upsert_pending_with_dedup`-style path.
- `RD-OPUS-10` Low — `src/compression/training_queue/mod.rs` — remove duplicate schema-version constants.
- `RD-OPUS-11` Low/Medium — `src/compression/training_queue/persistence.rs` — extract shared load-and-migrate helper for the three near-identical training-queue payload types.
- `RD-OPUS-12` Low — `src/storage/snapshots.rs` — avoid repeated scan/remove patterns during snapshot pruning; collapse into one delete/retain pass.
- `RD-OPUS-13` Medium — `src/storage/background_errors.rs` — keep `Silent` severity out of user UI but still emit debug/trace logs for observability.
- `RD-OPUS-14` Medium — `src/compression/codec.rs` — remove dual current-version sources; make dictionary versioning read from one owner.
- `RD-OPUS-15` Low/Medium — `src/storage/store_trait.rs` — take owned models in `save_local` where possible to avoid cloning large values into `spawn_blocking`.
- `RD-OPUS-16` Low — `src/storage/store_trait.rs` — thread already-unpacked snapshot value into compaction instead of unpacking twice.
- `RD-OPUS-18` Medium — `src/veilid/core/api.rs` — split initialization side effects out of `get_veilid_api()` into explicit initializer.
- `RD-OPUS-19` Low — `src/compression/samples.rs` — replace O(n) move-to-front LRU structure if repeated-hit rates justify it.
- `RD-OPUS-20` Low — `src/compression/training_queue/persistence.rs` — delete empty post-training pattern keys instead of serializing empty values back to storage.
- `RD-OPUS-21` Low — `src/veilid/config.rs` — flatten deeply nested platform `cfg` branches for base-dir selection.
- `RD-OPUS-22` Low/Medium — `src/sync/queue_policy.rs`, `src/sync/pending_ops/indexes.rs`, `src/models/pending_operation.rs` — store `target_key` as `Arc<str>` to cut repeated conversions/clones.
- `RD-OPUS-23` Low — `src/models/pending_operation.rs` — prefer `Option<String>` / `Option<Arc<str>>` over empty-string sentinel state for `last_error`.
- `RD-OPUS-24` Medium — `src/storage/store_trait.rs` — replace or explicitly justify byte-equality merge detection in `pull_and_merge`.
- `RD-OPUS-25` Low — `src/compression/recompression.rs` — remove extra allocation layers in recompression decode/re-encode paths.
- `RD-OPUS-26` Low — `src/compression/recompression.rs` — avoid loading every key eagerly when paged/batched migration path is available.
- `RD-OPUS-27` Low — `src/storage/signal_mutation.rs` — remove or justify low-value signal-mutation macros if inline calls are clearer.
- `RD-OPUS-28` Low — `src/storage/store_trait.rs` — standardize `Bytes::new()` vs `Vec::new()` empty enqueue conventions.
- `RD-OPUS-29` Low — `src/veilid/core/updates.rs` — simplify `process_updates` sender plumbing so function either owns setup or only consumes sender.
- `RD-OPUS-30` Low — `src/helpers/store_lock.rs` — prune lock registry only above a size threshold instead of every 64th access regardless of size.
- `RD-OPUS-31` Low — `src/models/totp.rs` — consider caching decoded secret/runtime data if repeated token generation becomes measurable.
- `RD-OPUS-32` Low — `src/sync/pending_ops/mod.rs` — document intended race-tolerant squash invariant so future refactors do not “fix” it wrong.
- `RD-OPUS-33` Low — `src/compression/codec.rs`, `src/compression/recompression.rs` — define named embedded-dictionary version constant instead of repeating raw `1`.
- `RD-OPUS-35` Low — `src/helpers/totp.rs` — avoid percent-decode allocation when input has no `%` or `+`.
- `RD-OPUS-36` Medium — `src/sync/pending_ops/mod.rs` — reuse already-opened table in `init_indexes` instead of reopening through helper APIs for each key.
- `RD-OPUS-37` Low — `src/storage/store_trait.rs` — reuse one table handle for dual-column `pull_and_merge` writes.

### No-action review notes

- `RD-OPUS-17` — `src/sync/handler.rs` — registry structure looked acceptable; no change unless handler-registration requirements change.
- `RD-OPUS-34` — `src/veilid/dict_sync.rs` — no substantive simplification/optimization issue was called out.

### Execution note for the appendix

- Land `High`/`Medium` appendix items inside the task bucket above that already touches same files; do not open dedicated cleanup branches for one-line simplifications during critical correctness work.
- Sweep remaining `Low` appendix items after Tasks 10-13 as one or two cleanup commits, grouped by subsystem (`chat/ui/platform` vs `storage/compression/infrastructure`).

### Previously missing first-pass findings (RD-GPT, recovered from original audit)

The original domain review had 58 findings; 5 were not captured in the initial addendum extraction. Added here:

- `RD-GPT-03` Medium — `src/user/auth.rs:49-51,291-294`, `src/user/pairing.rs:213-216` — device ID loading and nonfatal reporting are duplicated across signup/login/pairing flows; extract `populate_device_id(user, context)` helper.
- `RD-GPT-10` Medium — `src/session/phase.rs:67-72`, `src/user/auth.rs:142-144` — `set_session_crypto` is invoked before admission and again during `complete_admission`; make one layer responsible and add an assertion in the other.
- `RD-GPT-37` Medium — `src/components/settings/security/pin_change.rs:30-114`, `src/components/settings/security/password_change.rs:31-107` — security change components read the same `draft` signal in multiple separate render scopes, multiplying subscriptions; read/destructure once near the top.
- `RD-GPT-47` Medium — across `src/components/auth/` and `src/components/settings/security/` — same "validator hint / error text" rendering pattern appears across many auth/security forms; extract a shared `FieldHint`/`FieldStatusText` component.
- `RD-GPT-55` Medium — `src/platform/qr_scanner_linux.rs:77-84`, `src/platform/qr_scanner_windows.rs:87-97`, `src/platform/qr_scanner.rs:139-153` — same `rqrr` grayscale decode flow duplicated across three platform modules; centralize one shared grayscale decode helper.

### Low-value items explicitly deferred or dropped

The following appendix items were flagged as low-signal by the second-pass simplification review and should not block or pad execution tasks:

- `RD-GPT-29` — inline `enqueue_invite_retry`: too small unless surrounding function is already being rewritten.
- `RD-GPT-46` — inline `PairingFields`: cosmetic structure cleanup, no meaningful bug-surface reduction.
- `RD-GPT-45` — static-array theme dropdown: harmless duplication, not remediation-plan material.
- `RD-GPT-24` — `to_string().into()` conversion cleanup: style-level.
- `RD-OPUS-33` — named embedded-dictionary version constant: fine as opportunistic cleanup while in `codec.rs`, not a tracked task.

### Cross-cutting optimization themes (second-pass synthesis)

These three themes cut across multiple tasks and files. They are not new tasks but framing notes to help an implementer sequence related work correctly:

**Theme 1 — `Bytes` ↔ `Vec<u8>` is the #1 allocation tax across storage and DHT layers**

`codec::compress` returns `Bytes` but every consumer calls `.to_vec()` at `store.rs:169,180,202,203,242` and `table_store.rs:82`. On the write side, `set_dht_value` takes `Vec<u8>`, forcing `compressed.to_vec()` from `Bytes`. The systemic fix: make all internal load APIs return `Bytes` (zero-copy reference-counted) and convert to `Vec` only at the Veilid API boundary. This eliminates `.to_vec()` at 7+ sites and should frame Task 11 rather than be addressed as per-file fixes. `RD-OPUS-03` identifies the symptom but not the systemic fix.

**Theme 2 — `refresh_sync_status()` is a signal-write amplifier connecting queue internals to UI render cycles**

Every call writes to `SYNC_STATUS`, dirtying `activity_bar`, `activity_modal`, `chat_list`, and `nav_layout`. The current code fires ~12+ times per 10-op queue drain. Architectural fix: (a) remove per-op calls per `OPT-19`; (b) keep the existing hidden-`ActivityModal` visibility gate intact and reduce the remaining visible-summary subscribers via `ActivityBar` memoization plus a list-affecting chat-list version token. Those changes still cut the largest signal→render amplification chain in the app. Task 8 and Task 10 should therefore be executed together or in immediate sequence. Task 9 (build resilience, `build.rs` only) has zero overlap with signal writes or UI rendering and is safe to land between Tasks 8 and 10 without breaking this chain.

**Theme 3 — The `LocalConversation` clone chain has 3 redundant copies on every save**

The full send/merge/save path currently does: (1) load from disk → (2) mutate in-place → (3) `save(&conv)` → `save_with_key(&conv)` → `conv.clone()` [clone 1: full `LocalConversation`] → (4) `spawn_blocking(pack(...))` → `conv.as_message_page()` → `self.messages.clone()` [clone 2: full `Vec<FeedMessage>`]. Both clones are on the same hot path, must be fixed together per `OPT-04` + `OPT-15`, and share the same allocation profiling verification.

### Second-pass review provenance

- `bug-audit-opus` (claude-opus-4.6): found `STARTUP-01`, `SNAP-01`, `FEED-01`, `CHAT-10`; corrected `LAND-01`, `CHAT-08`, `OPT-08`, `OPT-13`, `SYNC-04`.
- `simplify-audit-gpt` (gpt-5.4): added `REF-01`–`REF-05`; flagged task structure corrections; identified low-value items to defer.
- `perf-audit-opus` (claude-opus-4.6): added `OPT-15`–`OPT-20`; identified double-fire path for `OPT-19`; synthesized three cross-cutting themes; corrected `OPT-04` scope and `OPT-12` verification gap.

---

## Third-Pass Audit Addendum (2026-04-17)

Full-codebase gap sweep: 5 parallel specialized agents (security/crypto, concurrency/resources, error handling, data integrity, platform/WASM) + direct grep/view investigation. All findings triaged; false positives dismissed (see end of section).

### Security

- `SEC-01` **High** — `src/user/pairing_crypto.rs:158` — pairing payload AEAD uses `None` AAD; version byte and sender metadata not bound into ciphertext. Attacker stripping version prefix not detected. → Task 5

- `SEC-03` **Medium** — `src/models/totp.rs:79` — TOTP `secret` field is plain `String` inside the CRDT doc; no per-field encryption beyond the DHT record-level password-derived secret. *[V4 correction: downgraded from Critical. Entire CRDT doc is encrypted at rest via AEAD pipeline (automerge → zstd → AEAD → storage). Risk is in-memory/debug-path exposure, not storage-at-rest.]* → Task 13

- `SEC-10` **Medium** — `src/helpers/crypto/encryption.rs:209` — conversation key wrapping uses AEAD but AAD does not bind the recipient identity key or record key; wrapped key blobs are portable across records. → Task 5

### Concurrency

- `CONC-10/16` **High** — `src/chat/watcher.rs:30–50`, `src/veilid/change_dispatcher.rs` — `CONVERSATION_META.with_mut()` called from multiple concurrent spawned tasks without serialization; read-modify-write across an `.await` point is a race. → Task 2

- `CONC-12` **High** — `src/chat/watch_lifecycle.rs:52–54` — `use_drop` spawns a plain `spawn()` without session guard; stale unwatch fires after logout against new session's records. → Task 2

- ~~`CONC-17`~~ **V4 DENIED** — `src/compression/recompression.rs:131` — originally claimed `OLD_VERSION_COUNT` only increments. Verification shows it decrements via `fetch_update` + `saturating_sub(total_migrated)`. Not a bug. Remove from Task 11 scope.

- ~~`CONC-19`~~ **V4 DENIED** — `src/compression/trainer.rs:66–83` + `src/compression/recompression.rs:68–84` — originally claimed epoch captured before spawn is a stale-session bug. Verification shows epoch is used for dedup (`TRAINER_EPOCH_STARTED.swap`) not session scoping. Intended behavior, not a bug. Remove from Task 9 scope.

- ~~`CONC-25`~~ **V4 DENIED** (extends ~~`FEED-01`~~) — `src/chat/record/feed_sync.rs:143–149` — originally claimed `feed_meta` persisted before `close_record` succeeds. Verification shows `feed_meta` is not persisted inside `write_archive_page`; it's returned to caller who writes it after success. Not a bug. Remove from Task 10 scope.

### Error Handling

- `ERR-07` **High** — `src/chat/record/bootstrap.rs:189–191` — provisional conversation row deletion error swallowed after DHT bootstrap succeeds; duplicate rows (provisional + final) persist and can cause sync loops. → Task 3

- `ERR-08` **High** — `src/chat/record/hydration.rs:207–211` — `ArchiveIndex` deserialization failure silently falls back to `ArchiveIndex::default()`; corrupted archive index replaced with empty = silent permanent message loss. Should surface as `BACKGROUND_ERRORS` entry. → Task 3

- `ERR-15` **Medium** — `src/sync/queue.rs:82–108` — wake-worker loop spawned without panic handler; uncaught panic stops queue scheduling permanently until restart. → Task 1

- `ERR-16` **Medium** — `src/platform/device_id.rs:20–35` — `get_or_try_init()` caches first error permanently; device ID generation failure is unrecoverable until app restart. Add retry path or clear on explicit re-init. → Task 7

- `ERR-17` **High** — `src/chat/invite.rs:114–126` — invite silently dropped (returns `Ok(())`) if `UserCtx` not yet loaded at delivery time; invite never re-queued or retried. → Task 3

### Data Integrity

- `DATA-03` **High** — `src/chat/watcher.rs:148–153` — watcher validates message sender by `username` (display field) not `identity_key`; two members with the same username pass validation, enabling spoofing. → Task 2

- `DATA-04` **High** — `src/chat/record/hydration.rs:133–137` — `my_feed_meta` silently set to `None` when `identity_key` position lookup fails; stale read pointers and wrong unread counts result. Should be an explicit error or warning. → Task 3

- `DATA-07` **Medium** — `src/chat/models/feed.rs:75–78` — `add_message()` overwrites `page_seq_end = msg.seq` without monotonicity check; out-of-order inserts corrupt archive seq ranges used by hydration. → Task 10

- `DATA-08` **Medium** — `src/chat/storage/codec.rs:250–262` — nested Cap'n Proto sub-model schema versions not migrated independently; only top-level `LocalConversation` version triggers rewrite, silently leaving sub-model fields at old layout. → Task 12

- `DATA-09` **Medium** — `src/models/pending_operation.rs:258–279` — `Model` `OpType` `model_id` not validated on deserialize; empty-string roundtrip causes all `Model("")` ops to collide on the same lane key. Add non-empty assertion on load. → Task 1

### Account Deletion Gap

- `ACC-01` **High** — `src/user/store.rs:256–301` / `src/user/crypto.rs:124–131` — `delete_all_user_data` does not clear: (a) `oo_pending_ops` and `oo_dead_letters` rows for the deleted account, (b) snapshot table rows (no `delete_all_for_account` in `storage/snapshots.rs`), (c) device identity row in `oo_device` table. Deleted-account pending ops continue draining post-deletion; snapshot data leaks to any next account using the same device storage. → Task 6

### Platform

- `PLAT-05` **Medium** — `src/veilid/config.rs:12–16` — iOS/Android path constructed from `HOME` env var, which is unreliable on mobile; fallback is relative `./.veilid` which may not be writable or survive app suspension. Use platform Documents/Application Support directory APIs. → Task 7

- `PLAT-08` **Medium** — `native/apple/Sources/DeepLinkPlugin.swift:9,14` — `nonisolated(unsafe) var pendingUrlValue: String = ""` mutated from multiple threads (URL callback + main thread read); no lock or actor isolation. Concurrent writes can corrupt the pending URL string. → Task 7

### Dismissed false positives (third pass)

- `PLAT-01` — `Local::now()` in `helpers/time.rs:8` — chrono has `wasmbind` feature in `Cargo.toml:38`; WASM-safe.
- `PLAT-02` — `tokio::sync::Notify` — tokio `sync` feature works on WASM; not a panic risk.
- `CONC-15/28` — `OwnedSemaphorePermit` is RAII; releases automatically on task abort/panic.
- `ERR-02` — `unreachable!()` in `samples.rs:29` is const-eval path; `SAMPLE_LRU_CAPACITY` is never 0.
- `DATA-01` — `msg_id` silent-loss risk mitigated: `dedup_key()` falls back to `seq:sender`.
- `SEC-08` — PIN modulo bias acknowledged in code comment; acceptable given 5-minute TTL.
- `SEC-07` — Random AEAD nonce; domain separation not required.
- `SEC-01` — deep review showed pairing version/expiry/key metadata already live inside encrypted plaintext; AAD hardening may still be desirable, but the originally claimed version-stripping bug is not present in current code.
- `CONC-10/16` — open-coded `CONVERSATION_META` mutation is still drift-prone, but the specific across-`await` signal race claim was not substantiated in current code.
- `ERR-16` — `tokio::sync::OnceCell::get_or_try_init()` does not cache errors permanently; failed device-ID initialization can retry.
- `DATA-08` — nested `LocalConversation` sub-models already migrate independently via per-submodel `migrate_and_unpack()` plus `requires_rewrite`.
- `PLAT-08` — the Swift deep-link pending URL slot is protected by `NSLock`; no current race is proven.

### Third-pass review provenance

- `security-crypto-agent` (claude-haiku-4.5): flagged SEC-01, SEC-03, SEC-07 (dismissed), SEC-10.
- `concurrency-resource-agent` (claude-haiku-4.5): flagged CONC-10/16, CONC-12, CONC-15 (dismissed), CONC-17, CONC-19, CONC-25, CONC-28 (dismissed).
- `error-handling-agent` (claude-haiku-4.5): flagged ERR-02 (dismissed), ERR-07, ERR-08, ERR-15, ERR-16, ERR-17.
- `data-integrity-agent` (claude-haiku-4.5): flagged DATA-01 (dismissed), DATA-03, DATA-04, DATA-07, DATA-08, DATA-09.
- `platform-wasm-agent` (claude-haiku-4.5): flagged PLAT-01 (dismissed), PLAT-02 (dismissed), PLAT-05, PLAT-08.
- Direct investigation (grep/view): confirmed ACC-01 (account deletion gap), CONC-19 epoch-start dedupe race, PLAT-05 mobile base-dir issue, DATA-03 username vs identity_key.

---

## Fourth-Pass Source Verification (2026-04-18)

6 parallel agents verified 52 findings against actual source code. All `*[V4 ...]` annotations above come from this pass. Plan corrections applied inline.

### Verification verdicts

**Confirmed (33):** SYNC-03, SYNC-05, SYNC-08, SYNC-09, SYNC-10, DATA-07, DATA-09, ERR-15, CHAT-03, CHAT-04, CHAT-05, CHAT-08, CHAT-09, CHAT-10, CHAT-11, AUTH-02, AUTH-05, AUTH-09, STARTUP-02, LAND-01, LAND-02, LAND-03, LAND-05, BUILD-01, COMP-01, OPT-04, OPT-11, OPT-15, OPT-19, SNAP-01, FEED-02, SEC-03 (severity corrected), OPT-10 (severity corrected).

**Partially confirmed (12):** SYNC-01 (root cause = ID reuse, not just row deletion), SYNC-02 (`is_current` structurally broken by ID reuse), SYNC-04 (orphans `pending_by_id` + BTreeSet), AUTH-01 (epoch guard narrows race), AUTH-04 (persistent counter survives remount; timer doesn't), ACC-01 (misses pending_ops + snapshots, device is correct), CHAT-01 (narrower — multi-device race only), OPT-09 (fast path cheap), OPT-17 (inside `use_memo`), SYNC-06 (only key-ring skipped, not manifest), STARTUP-01 (narrow race window), PLAT-05 (iOS fine, Android problematic).

**Denied (4):** FEED-01 (pointer not written before data), CONC-25 (`feed_meta` not persisted in `write_archive_page`), CONC-17 (counter decrements via `fetch_update`), CONC-19 (epoch used for dedup, intended behavior).

### Plan corrections applied

1. **Task 1:** Added explicit `handle_success` `is_current` check (missing root cause criterion)
2. **Task 7:** Split into 7A (startup/Veilid), 7B (deep-links/URL), 7C (production config/external blocker)
3. **Task 10:** Removed FEED-01 and CONC-25 (false positives)
4. **Task 11:** Removed CONC-17 (false positive); downgraded OPT-09 and OPT-10
5. **Task 9:** Removed CONC-19 (false positive)
6. **Severity corrections:** CHAT-01 Crit→High, SEC-03 Crit→Med, OPT-09 High→Med, OPT-10 High→Med, OPT-17 Med→Low/Med
7. **Nuances added:** AUTH-01 epoch guard, AUTH-04 persistent counter, SYNC-01/02 ID reuse root cause, SYNC-06 manifest handled indirectly, STARTUP-01 narrow window, OPT-17 inside `use_memo`
8. **Wave schedule:** Updated for 7A/7B/7C split; 7C can land in Wave 0 as placeholder

### Fourth-pass review provenance

- 6 parallel `general` subagents (claude-opus-4.6): sync/queue verification, chat/invite/signal verification, auth/session verification, startup/platform verification, perf/compression verification, snapshot/feed/watcher verification. Each read actual source lines and returned per-finding verdicts with exact line citations.
