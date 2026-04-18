When installing any tool or dependency, ALWAYS search the internet for the latest version first. Do not rely on stale snippets or outdated documentation.

# Documentation & Code Lookup Preference

**ALWAYS prefer checking LOCAL source code first** when understanding APIs or behavior. If a crate is already in `Cargo.toml`, its source is available locally — **never** search the web or fetch from GitHub when you can read the actual code from the cargo cache.

## Local Source Lookup (MANDATORY)

1. **Git dependencies** (e.g., `dioxus`, `veilid-core`, `recapn`): Source lives in `~/.cargo/git/checkouts/`. Find the correct checkout dir and revision:
   ```
   # Find the checkout directory
   find ~/.cargo/git/checkouts -maxdepth 2 -name "<crate>*" -type d
   # Find the active revision from Cargo.lock
   grep -A3 'name = "<crate>"' Cargo.lock
   ```
2. **crates.io dependencies**: Source lives in `~/.cargo/registry/src/`. Find by crate name + version:
   ```
   find ~/.cargo/registry/src -maxdepth 1 -name "<crate>-<version>" -type d
   ```
3. **Only fall back to web** if the crate is NOT in `Cargo.toml` / `Cargo.lock` (i.e., you're evaluating a new dependency).

## Lookup Priority

| Priority | Source | When |
|----------|--------|------|
| 1 | `~/.cargo/git/checkouts/` | Git deps already in `Cargo.toml` |
| 2 | `~/.cargo/registry/src/` | crates.io deps already in `Cargo.toml` |
| 3 | Local `docs/` or `README.md` | Project-specific docs |
| 4 | `docs.rs` / crate source on GitHub | Only for NEW deps not yet in the project |
| 5 | Web search | Last resort for new/unknown APIs |

## Key Local Paths

| Dependency | Local Source Path |
|------------|-------------------|
| Dioxus | `~/.cargo/git/checkouts/dioxus-*/` → `packages/dioxus/`, `packages/native/`, etc. |
| Veilid | `~/.cargo/git/checkouts/veilid-*/` → `veilid-core/src/` |
| recapn | `~/.cargo/git/checkouts/recapn-*/` |
| All others | `~/.cargo/registry/src/index.crates.io-*/` |

When docs conflict with code, **code wins**. Local source is always more accurate than web documentation.

You are an expert [Dioxus](https://dioxuslabs.com/learn) assistant. Prefer local source code and official repo examples over stale web snippets.

Provide concise code examples with detailed descriptions

# Documentation Sync Policy

**After every code change, update all affected documentation before committing.** Documentation drift is a bug.

Files to check after any change:
* **`README.md`** — architecture, features, user flows, DHT structure, global signals, project structure tree
* **`AGENTS.md`** — coding rules, key components table, conventions, project structure summary

What triggers a doc update:
* Adding/removing/renaming a route, feature, or component
* Changing default behavior (e.g., default landing page, auth flow)
* Adding/removing a global signal or DHT subkey
* Changing the sync pipeline, compression, or security model
* Adding/modifying a coding convention or lint rule

**Rule:** Treat the commit as incomplete if docs are stale. Review both files in the same PR/commit as the code change.

# Agent Fast Start

Use this file as the **execution ruleset**. Use linked docs in `docs/` for deep architecture details.

## Task Routing Matrix (read before editing)

| If your task touches... | Read first |
|---|---|
| DHT subkeys, child records, `FeatureId`, SMPL record layout | [docs/dht-architecture.md](docs/dht-architecture.md) |
| Pending operations, drain loop, retries/DLQ, handler dispatch | [docs/sync-pipeline.md](docs/sync-pipeline.md) |
| Watch lifecycle, `ValueChange` handling, conversation watch manager | [docs/watch-system.md](docs/watch-system.md) |
| `app_message`, typing/read signals, route blobs, peer route resolution | [docs/peer-signaling.md](docs/peer-signaling.md) |
| Session guards, spawn patterns, signal safety, lock usage | [docs/concurrency.md](docs/concurrency.md) |
| zstd dictionary training/recompression/versioning | [docs/compression.md](docs/compression.md) |
| Tailwind/DaisyUI/CSS-first conventions and page sizing | [docs/ui-conventions.md](docs/ui-conventions.md) |

# Project Overview

This is a local-first, decentralized, peer-to-peer, distributed, agentic, reactive AI platform built with Dioxus. The application features:

* User authentication with password/PIN/biometric verification
* Decentralized identity management via Veilid DHT
* Cross-device synchronization using Cap'n Proto serialization
* Activity telemetry and recovery UI (queue, DLQ, training, recompression)
* Reusable QR acquisition/share flows across pairing, contacts, and TOTP
* Multi-platform support (Web, Desktop, Mobile)
* Advanced UI with Tailwind CSS, DaisyUI, and custom plugins

# Veilid Integration

This project uses [Veilid](https://veilid.com) as its decentralized networking and storage foundation with automatic zstd compression at level 22.

## Core Architecture

* **DHT Storage**: DFLT(16) identity records with subkeys for profile, security, app state, encrypted keypair, and pointers to child records; child records (e.g. DFLT(1) for TOTP) hold feature-specific data
* **Registry Pattern**: Subkey 4 acts as a dynamic `Registry` (Automerge map of `feature_id -> record_key`) enabling near-infinite growth beyond the top-level record's 8KB limit.
* **Local Storage**: Veilid TableDB with automatic zstd compression
* **Conflict Resolution**: Automerge CRDTs via autosurgeon with native `doc.merge()` for cross-device syncing
* **Security**: End-to-end AEAD encryption. Identity records use password-derived secrets (Argon2 with `OO_APP_PEPPER`). Conversation records use a per-conversation symmetric key distributed via DH-wrapped key ring (manifest subkey 2).
* **Pipeline**: All data → ZSTD compression (level 22, trained dictionary) → AEAD encryption → storage. Automerge CRDTs for conflict-free sync.
* **Compression framing policy**: Structured payloads use a version header plus an atomic `(dict_version, dict_bytes)` snapshot and decode with an exact dictionary version (no structured legacy frame fallback or plain-compat fallback). Plain payloads are raw zstd frames without a version header; the plain decoder still accepts legacy version-prefixed plain blobs during migration.
* **Dictionary retention policy**: The in-memory registry keeps only the hot `MAX_DICT_VERSIONS` window, but historical structured dictionaries remain persisted in `oo_dicts`, older versions are lazy-loaded on demand, and DHT sync publishes both the current blob and a retained recent-version bundle so fresh devices can decode older structured payloads.
* **Local dual-format policy**: Snapshot column is authoritative for local reads; automerge column is maintained for CRDT merge/sync workflows, not migration fallback reads. Dual-format tables keep the authoritative snapshot in column 0 and reserve a NUL-prefixed column-1 currentness hash derived from that snapshot so `pull_and_merge()` can skip rebuilding column 1 when it is already current.

## DHT Record Structure

See `README.md § DHT Record Structure` for the full subkey map (0–15).

**Coding rules:** Each subkey is independently encrypted and compressed. Features resolve child record keys via `user::record::resolve_child_key_for_id()`. New features must claim the next available subkey and update both README.md and this file. `FeatureId` is a string-based newtype (`struct FeatureId(pub Arc<str>)`) — not an enum.

Subkey 8 carries per-device route blobs (multi-entry binary format) for direct `app_message` delivery. Each device publishes its own route entry keyed by `device_id()`. Signals fan out to all non-stale device routes with a 500ms per-route timeout.

## Key Components

| File | Purpose |
|------|---------|
| `config.rs` | Centralized tuning constants: app identity (`APP_ID`, `VEILID_SUBDIR`), validation limits, crypto sizes, timing, compression, sync queue, QR, deep links |
| `build.rs` | Build-time schema compilation, about metadata generation, and embedded structured dictionary bootstrap; skips retraining with a cargo warning when filtered samples are empty or unchanged |
| `veilid/core/api.rs` | Veilid API singleton lifecycle (`get_veilid_api`, `veilid_shutdown`), update-ingress install/cleanup, startup recovery |
| `veilid/core/updates.rs` | Veilid update ingress: bounded app/route workers, latest-state attachment/network coalescing, dirty-key `ValueChange` resync |
| `veilid/config.rs` | Platform-specific Veilid data directory selection (desktop app data, iOS Application Support, Android app files) |
| `veilid/startup.rs` | Pre-network initialization (compression + samples) |
| `veilid/store.rs` | Generic DHT CRUD (compress + encrypt; encrypt-only variants for dict blobs); `reconcile_write` / `reconcile_write_open` for CRDT DHT writes (load existing → reconcile → store) |
| `veilid/table_store.rs` | Local key-value storage with compression, column-aware handle caching, per-table/per-column-count init locks, and row-level write locks |
| `veilid/sync_manager.rs` | DHT record open/close lifecycle with timeout |
| `veilid/dict_sync.rs` | DHT dictionary synchronization (subkeys 5–7: meta + current blob + retained bundle) |
| `veilid/change_dispatcher.rs` | Secondary bounded dirty-key dispatcher for deferred DHT `ValueChange` events with overflow-triggered conversation resync |
| `user/record.rs` | Identity-specific layer with automerge; child record management (`resolve_child_key_for_id`) |
| `user/watcher.rs` | DHT ValueChange watcher for identity record updates |
| `user/sync_ops.rs` | Identity sync operations (profile, security, children, pointers) |
| `user/sync_models.rs` | SyncProfile, SyncSecurity automerge CRDT models for DHT sync |
| `user/sync_bridge.rs` | User sync bridge (local persistence, pending-op enqueue, hydration handoff) |
| `user/ctx.rs` | `UserCtx` — lightweight user identity snapshot from `USER` signal (`try_current`, `storage_key`, `enqueue`). Domain layers self-resolve user context internally instead of receiving it as a parameter. |
| `user/validation.rs` | Shared username/password/PIN/DOB validators and pairing validation helpers |
| `user/crypto.rs` | Session admission (`admit_user`, `log_out`, `delete_current_account`), biometric check/enroll; delegates to `session_phase` for state transitions |
| `user/pairing_crypto.rs` | Pairing payload encrypt/decrypt (`generate_pairing_payload`, `decrypt_pairing_payload`), `PairingError` enum |
| `user/pairing.rs` | Device pairing prepare flow (`new_device_login`, `stage_device_login`): DHT hydration, same-identity account-id reuse, and staged post-admission local commit/hydration bootstrap |
| `user/password.rs` | Password hashing, PIN hashing, password change flow |
| `user/onboarding.rs` | Post-registration onboarding fields (DOB, PIN, terms, biometrics) + DHT identity creation |
| `user/session_crypto.rs` | Per-user `SessionCrypto` cache (`set_session_crypto`, `get_session_crypto`, `get_session_dht_secret`) |
| `user/store.rs` | Local user persistence via Veilid `TableDB` (encrypted load/save/delete/list), double-checked process-local remember-me wrap-key caching, and deleted-account cleanup for queue/snapshot/device rows |
| `user/codec.rs` | (private) User model serialization codec |
| `user/identity_context.rs` | Identity sync context (`sync_subkey`, `sync_child_crdt`, `sync_pointers`, `write_keypair`, `publish_dicts`) |
| `chat/invite.rs` | Durable conversation invite persistence/accept handlers: account-scoped pending-invite restore, proof-verified invite-ack completion, head-first accept hydration, sender-signed `NewData` fan-out, and pending-invite reset helper for session cleanup |
| `chat/signal/` | `PeerSignal` enum + mixed-version wire format, bounded-concurrent route lifecycle/fanout (`send_signal()`, `send_prepared_signal()`, `publish_local_route()`), sender-proof verification in `handle_app_message()` dispatch (files: `routes.rs`, `wire.rs`, `dispatch.rs`) |
| `chat/record/mod.rs` | Public facade, shared constants (`OWNER_SUBKEY_COUNT`, etc.), subkey math |
| `chat/record/bootstrap.rs` | `build_local_conversation` (local-only; caller-supplied keypair), `bootstrap_conversation_dht` (queue handler for `ConvRecordCreate`) |
| `chat/record/feed_sync.rs` | `sync_conv_feed` with idempotent archive rotation/staging, `split_for_rotation`, `sync_conv_manifest`, `sync_conv_roster`, `sync_conv_key_ring` |
| `chat/record/hydration.rs` | Single-open head hydration, reusable background archive backfill, `hydrate_conversation`, `hydrate_all_conversations`, `load_archive_chain`, malformed-key-safe progress tracking, failed hydration tracking |
| `chat/record/sync_ctx.rs` | `ConvSyncCtx`, `conv_sync_preamble`, `conv_target_and_local`, `with_conv_sync_ctx` |
| `chat/watcher.rs` | Incremental SMPL conversation watcher: manifest/roster/key-ring/feed-meta/head-page refresh, roster-slot sender validation, and lazy archive backfill |
| `chat/hooks.rs` | `use_chat_store` composition hook: shared chat/head-loading state + orchestration across send/typing/watch flow modules |
| `chat/message_send_flow.rs` | Message-send flow logic (group-aware signaling, sender-signed read/new-data hints, peer-key usage, roster validation before optimistic append, delivery/persist pipeline, inline send error updates, `enqueue_and_signal` extraction) |
| `chat/typing_flow.rs` | Typing signal flow (throttled start/stop typing emits, resolving current peers when the cache is cold, conversation-scoped typing state updates) |
| `chat/watch_lifecycle.rs` | Session-guarded chat DHT watch lifecycle flow used by hooks/manager, with generation invalidation for rapid conversation switches |
| `chat/chat_helpers.rs` | Contact input parsing, structured add-contact flow + `add_contact_from_input` wrapper, undo cleanup/cancellation for provisional conversations + queued bootstrap/invite work, `retry_pending_contact`, `finalize_conversation_bootstrap`, and durable invite-delivery enqueue (`ConvInviteSignal`) |
| `chat/models/manifest.rs` | Conversation manifest + roster models (ConversationManifest, ConversationRoster, MemberEntry); `ConvSubkey` marker trait for SMPL record subkey types |
| `chat/models/manifest.rs` | Conversation key ring (ConversationKeyRing, KeyRingEntry) + conversation key cache |
| `chat/models/feed.rs` | Participant feed + message page models within SMPL record (ParticipantFeedMeta, MessagePage, FeedMessage) + archive pagination models (ArchiveIndex, SeqRange) |
| `chat/storage/mod.rs` | Local conversation models (`LocalConversation`, `ConvKey`) + conversation/invite storage re-exports |
| `chat/storage/codec.rs` | Cap'n Proto pack/unpack for all conversation sub-models |
| `chat/storage/crud.rs` | Local conversation storage CRUD (load/save/delete with account scoping) |
| `chat/storage/pending_invites.rs` | Account-scoped pending-invite persistence across restart/logout + account cleanup helpers |
| `chat/manager.rs` | Conversation manager (`HashMap<Arc<str>, WatchState>`) + session-aware DHT watch lifecycle |
| `chat/models/conversation.rs` | Conversation model, ConversationIndex, `mutate_entry` helper, domain-owned `CONVERSATION_META` mutation/reset helpers, and the `CONVERSATION_LIST_VERSION` invalidation token |
| `chat/models/contact.rs` | Contact management and resolution |
| `components/auth/attempt_controller.rs` | Shared latest-attempt-wins controller for login/signup and pairing async flows (cancel/reset/currentness/task tracking) |
| `components/auth/login_signup.rs` | Reactive credential check with stale-task cancellation/discard + staged remember-me finalization for the winning admission attempt |
| `components/auth/pairing.rs` | Device pairing UI: explicit QR generation / pair submit, scan/import entry points, PIN+password verification flow with staged post-admission local commit for the winning attempt |
| `components/auth/pairing/flow.rs` | Pairing flow logic: share generation, device pairing preparation, error messages, input normalization |
| `components/auth/pin_gate.rs` | PIN verification gate for session resume with durable cooldown recovery and storage-error handling |
| `components/features/totp.rs` | TOTP setup/manage UI flow (manual secret + QR enrollment) |
| `components/features/ai.rs` | AI assistant page (placeholder) |
| `components/features/calendar.rs` | Calendar page (placeholder) |
| `components/features/calls.rs` | Voice/video calls page (placeholder) |
| `components/features/chat/add_contact.rs` | Add contact UI (input parsing + invite flow) |
| `components/features/chat/chat_list.rs` | Contact filters + conversation preview/unread projection from synced index, using router navigation for conversation entry |
| `components/features/chat/conversation_view.rs` | Conversation timeline UI, router-aware back navigation, head-first loading/backfill state, typing throttle, and send interactions |
| `components/shared/modal_dialog.rs` | Shared modal shell with native `<dialog>` semantics (backdrop, Escape, focus handoff/return) |
| `components/shared/qr_acquire_buttons.rs` | Shared camera scan + image-upload QR intake controls |
| `components/shared/qr_scanner_overlay.rs` | Fullscreen QR scanner overlay (WASM camera + native FFI fallback) |
| `components/shared/qr_share_card.rs` | Shared QR card with download, image share, copy, and rich share text actions |
| `components/shared/shared_widgets.rs` | Shared page primitives (`CenteredPage`, `OrDividerLink`) used across auth and onboarding |
| `components/shared/theme_dropdown.rs` | Reusable theme dropdown (System/Light/Dark); `compact` prop for icon-only vs icon+label trigger |
| `components/shared/glitch_text.rs` | Animated glitch-styled text component |
| `components/shared/placeholder.rs` | Generic placeholder/empty-state widget |
| `components/shared/page_not_found.rs` | Fallback route UI with glitch-styled 404 rendering |
| `components/overlays/activity_bar.rs` | Top-right status indicator (network + queue/training/recompression state) |
| `components/overlays/activity_modal.rs` | Activity detail modal (queue + DLQ timeline + background task state); DLQ bulk actions (`dismiss_all_dead_letters`, `retry_all_dead_letters` — concurrent) |
| `components/overlays/activity_panels.rs` | Activity sub-panels: `ActivityStats`, `BackgroundTasks`, `EmptyActivityState`, `BackgroundErrorsPanel` |
| `components/overlays/activity_timeline_row.rs` | Timeline row primitives + dead-letter retry/dismiss actions |
| `components/overlays/deep_link_toast.rs` | Auto-dismiss success toast with undo for deep-link add-contact actions + explicit reset helper for session cleanup |
| `components/overlays/error_toast.rs` | Transient error toast notifications |
| `components/overlays/post_register.rs` | Post-registration orchestrator + route handoff helpers |
| `components/overlays/post_register/steps.rs` | Onboarding step components (TermsStep, DobStep, PinStep, BiometricsStep, CompleteSetupButton, StepCollapse) |
| `sync/queue.rs` | Lane-based parallel drain loop (`JoinSet` + `LaneKey`); per-lane serial, cross-lane concurrent; active-user prioritization, pre-dispatch currentness + deleted-account tombstone gating, retry, and DLQ |
| `sync/queue_policy.rs` | `OpFamily` enum, `LaneKey`, `MAX_CONCURRENT_LANES`, ready window, retry/dead-letter decisions, per-op-type `retry_params` |
| `sync/pending_ops/` | Queue persistence with per-dedup-key latest-owner semantics, self-healing dedup + username-cleanup indexes, and dead letter queue (split: `indexes.rs`, `storage.rs`) |
| `sync/orchestrator.rs` | Network-change `Notify` for background tasks |
| `sync/handler.rs` | Dynamic op + model handler registries (replace monolithic `execute_operation` / `dispatch_model` matches) |
| `sync/mutate.rs` | Unified mutation API: `mutate()` (lock→load→closure→save→enqueue) and `load()` |
| `sync/init.rs` | Table-driven handler registration at startup (identity/child/conversation/system groups) |
| `sync/system_ops.rs` | System-level sync handlers extracted from init (AppState + directory sync) |
| `compression/codec.rs` | Structured-versioned/plain-raw zstd with atomic dictionary snapshots, lazy-loaded historical dicts, and pooled contexts |
| `compression/trainer.rs` | Background dictionary training (1hr min interval) |
| `compression/recompression.rs` | Recount + migrate old-version structured rows while retaining historical dict blobs locally |
| `compression/samples.rs` | Sample collection for dictionary training |
| `compression/patterns.rs` | Pattern extraction (n-grams, emojis, templates) |
| `compression/training_queue/` | Training queue persistence + CRDT sync for cross-device dictionary learning (split: `patterns.rs`, `persistence.rs`, `serialization.rs`) |
| `router/routes.rs` | `AuthRoute`, `OnboardingRoute`, `Route` enums with route macros |
| `router/nav_layout.rs` | Reorderable dock navigation (`NavLayout`, `DockSection`, drag-and-drop reorder) with default-route-only last-route restore that yields to pending deep-link actions |
| `router/helpers.rs` | Route persistence (`route_update_config`, `persist_nav_order`) via AppState sync-mutate updates |
| `router/nav_item.rs` | `NavItemData` + `NavItemId` enum, static `NAV_ITEMS` array |
| `session/epoch.rs` | Session epoch guard, `SessionGuard`, `spawn_session_scoped` — stale async task cancellation |
| `session/phase.rs` | `SessionPhase` state machine (`Anonymous` → `PendingSecondFactor` → `Authenticated`); typed transitions replace ad-hoc signal writes, restore account-scoped pending invites during `complete_admission()`, await staged post-admission effects inline, keep `USER`/`SESSION` updates atomic, and centralize logout/account-switch UI resets via `clear_user_scoped_ui_state()` |
| `helpers/store_lock.rs` | Per-key async mutex for serializing local record mutations |
| `storage/signal_mutation.rs` | Shared macros for status-signal mutation patterns (`set_signal_state!`, `mutate_signal_state!`) |
| `helpers/about.rs` | Build metadata (version, commit hash) from `shared/about.json` |
| `platform/ffi_boundary.rs` | Shared FFI boundary parsing + result normalization helpers |
| `platform/deep_link.rs` | Deep link / universal link handling (platform-specific); startup capture, root-driven runtime refresh, pending-action/route peeks, and single-owner typed claims for nav vs pairing consumers with structured add-contact payloads |
| `platform/qr.rs` | QR rendering bundle (`ShareableQrData`) for SVG/WebP/link generation |
| `platform/device_id.rs` | Persistent app-level device identity (`device_id`, `device_label`, `set_device_label`) |
| `platform/qr_scanner.rs` | Cross-platform scanner bridge (WASM camera + native FFI + V4L2 + image decode) |
| `platform/qr_scanner_linux.rs` | Linux V4L2 camera capture + rqrr QR decode |
| `platform/qr_scanner_mobile.rs` | iOS/macOS/Android native FFI scanner plugin |
| `platform/qr_scanner_wasm.rs` | WASM file-picker/camera + canvas decode + rqrr |
| `platform/qr_scanner_windows.rs` | Windows MediaCapture + rqrr |
| `platform/share.rs` | Platform I/O: clipboard, download, share sheet |
| `platform/share_urls.rs` | Share URL builders/parsers (`contact_share_url`, `pairing_share_url`, borrowed-or-owned `ShareUrl<'_>` parsing, `ShareBundle`, token extraction, canonical universal-link formatting, `json_escape`) |
| `platform/theme.rs` | Root `<html>` theme sync helper (`sync_root_data_theme`) with typed WASM DOM path + native eval fallback |
| `helpers/hooks.rs` | Reusable Dioxus hooks (countdown timer) |
| `helpers/network.rs` | Network status monitoring (`NetworkStatus` type, offline-aware utilities) |
| `storage/automerge.rs` | Automerge document management (reconcile, merge, hydrate) |
| `storage/background_errors.rs` | Global `BACKGROUND_ERRORS` signal with `ErrorSeverity` + `op_id`/`op_type`/`target_key` fields; non-fatal reporting helpers (`spawn_report`, `report_nonfatal`) |
| `storage/merge_under_lock.rs` | Shared watcher mutation helper for lock -> load -> merge -> save local storage flows |
| `storage/store_trait.rs` | `CrdtModel` + `DhtSubkey` traits for dual-format sync + snapshot-hash automerge currentness markers |
| `storage/snapshots.rs` | Snapshot archive, serialized per-model/account index maintenance, stale-safe auto-compaction (16 KB threshold), retention policy, time-travel API |
| `storage/sync_status.rs` | `SYNC_STATUS` global signal + queue phase tracking |
| `storage/training_status.rs` | `TRAINING_STATUS` global signal for dictionary trainer lifecycle |
| `storage/hydration_status.rs` | `HYDRATION_STATUS` global signal for post-pairing conversation hydration progress + timeout; reset via `clear_hydration_status()` during session cleanup |
| `storage/upgrade_status.rs` | `UPGRADE_STATUS` global signal for recompression progress |
| `storage/migration.rs` | Versioned schema migration registry |
| `helpers/validation/totp.rs` | TOTP URI validation (parse, decode, generate) |
| `helpers/capnp.rs` | Generic Cap'n Proto pack/unpack helpers using `recapn` with packed encoding |
| `helpers/totp.rs` | TOTP generation/validation helpers (QR parsing, token generation, encryption) |
| `helpers/crypto/encryption.rs` | App pepper, AEAD encrypt/decrypt, password-derived DHT secret helpers |
| `models/app_state.rs` | Persisted UI state (nav order, theme) — dual-format `CrdtModel` (Cap'n Proto + automerge) |
| `models/pending_operation.rs` | `PendingOperation` model + `OpType` enum for sync queue operations |
| `helpers/async_utils.rs` | Cross-platform time + sleep helpers (`now_epoch_millis`, `now_epoch_secs`) — WASM-safe |
| `helpers/time.rs` | Chrono-backed calendar/date helpers (DOB parsing/age math, local timestamp formatting) |
| `veilid/core/keys.rs` | Record-key parsing helpers (`parse_record_key`) |
| `components/settings/snapshots.rs` | Data & Backups UI (snapshot history, manual backup, retention settings) |
| `components/settings/account.rs` | Account management page (delete account + shared confirmation dialog) |
| `components/settings/profile.rs` | Profile editing page (date of birth) |
| `components/settings/security/` | Security settings sub-components: `pin_change.rs`, `password_change.rs`, `biometric_toggle.rs` |

## Global State Governance

- **App-level globals** (`USER`, `SESSION`, `NAV_BAR_ITEMS`, `LAST_ACTIVE_ROUTE`, `THEME`, `NETWORK_STATUS`, `CONVERSATION_META`) are declared in `src/main.rs`; `CONVERSATION_META` writes/reset should still flow through `chat::conversation` helper APIs.
- **Operational globals** (`SYNC_STATUS`, `TRAINING_STATUS`, `UPGRADE_STATUS`, `HYDRATION_STATUS`, `BACKGROUND_ERRORS`) are declared in `src/storage/` with domain-specific update helpers.
- **Domain-local statics/caches** stay in domain ownership (`src/chat/*`, `src/veilid/*`, `src/compression/*`, `src/user/*`) instead of moving into shared utility modules; for example, `chat::conversation` owns the chat-list invalidation token.
- **`src/user/store.rs`** owns the process-local `DEVICE_WRAP_KEY` cache for remember-me password-hash wrapping; it mirrors `oo_device`, uses a double-checked cache around device-table I/O, and is cleared when final-account cleanup removes device rows.
- **Discoverability index**: keep `README.md § Global State Index` updated whenever adding/removing/renaming statics, signals, or caches, and when ownership/lifecycle semantics change.
- **When adding a new global/static**:
  - declare it in the narrowest owning module
  - provide nearby mutation/access helpers (avoid ad-hoc writes)
  - never access `GlobalSignal` from `tokio::spawn`; use `spawn`/session guards
  - update `README.md § Global Signals`, `README.md § Global State Index`, and this section in the same PR

# Project Structure

See `README.md § Project Structure` for the full annotated directory tree.

Key directories for coding context:

| Directory | What lives here |
|-----------|----------------|
| `src/router/` | Route enums (`AuthRoute`, `OnboardingRoute`, `Route`), nav layout, route persistence |
| `src/components/` | UI components grouped by domain: `auth/`, `settings/`, `features/`, `shared/`, `overlays/` (includes QR primitives + activity overlays) |
| `src/chat/` | Chat domain: `models/` (conversation, contact, manifest, feed), `signal/` (peer signaling), `storage/` (local conversation store + pending-invite persistence), `record/` (SMPL record CRUD, sync, hydration), hooks, watchers, invite, watch lifecycle |
| `src/user/` | Unified user domain: `model.rs` (User struct + sub-structs, `Packable` trait), auth, password, pairing, session crypto, identity record CRUD, identity context, watcher, sync ops/models/bridge, validation, crypto helpers, user context |
| `src/session/` | Session lifecycle: `epoch.rs` (session guard, `spawn_session_scoped`), `phase.rs` (session phase state machine) |
| `src/sync/` | Sync pipeline: `pending_ops/` (queue persistence + indexes), drain loop, network-change orchestrator, handler registry, unified mutation API |
| `src/storage/` | Cross-domain storage infrastructure: CrdtModel/DhtSubkey traits, automerge helpers, snapshots, migration, sync/training/upgrade status signals, background errors |
| `src/platform/` | Platform-specific bridges: QR scanner/rendering, native sharing, deep links, FFI boundary helpers |
| `src/helpers/` | Remaining cross-domain utilities: `crypto/`, `validation/`, hooks, network, store lock, async utils |
| `src/models/` | Data models: `totp.rs`, `app_state.rs`, `pending_operation.rs` (user models in `src/user/`, chat models in `src/chat/models/`) |
| `src/compression/` | zstd codec, dictionary training, sample collection, pattern extraction, recompression, `training_queue/` |
| `src/veilid/` | Veilid DHT layer: API lifecycle (`core/`), DHT store, table store, sync manager, dict sync |
| `src/schemas/` | Cap'n Proto `.capnp` schema files (compiled via `build.rs`) |
| `landing/` | Astro static site for `oo-app.pages.dev` — contact invite, pairing redirect, marketing, and `/c/*` `/p/*` universal-link fallback rendering via `src/lib/share-route.ts` (legacy fragments still readable during rollout) |
| `src/bin/` | Sample generator binary (`sample_generator.rs`) for dictionary training data |

## Import Paths

All internal imports use canonical paths. No re-export shims exist. Use: `session::`, `storage::`, `platform::`, `user::identity_context`, `user::sync_models`.

## Module Boundary Rules

### `helpers/` boundary (prevent catch-all growth)

- `src/helpers/` is reserved for remaining cross-domain utilities (`crypto/`, `validation/`, hooks, network, store lock, async utils). No re-export shims remain.
- Platform bridges live in `src/platform/`. Storage/sync infrastructure lives in `src/storage/`. Session management lives in `src/session/`.
- If a helper is primarily used by one domain, keep or move it to that domain (`src/chat/`, `src/user/`, `src/compression/`). User-specific helpers (validation, crypto, context) have been consolidated into `src/user/`.
- Prefer narrow modules with explicit purpose over broad grab-bag helper files.

### `user/` internal service boundaries

- Keep internal boundaries explicit to reduce fan-out:
  - **Crypto ops** (`crypto.rs`): biometric check/enroll, pairing payload encode/decode; session transitions delegated to `session::phase`
  - **Session/auth ops** (`auth.rs`): login state, pending user, session transitions
  - **Store/sync ops** (`store.rs`, `sync_bridge.rs`): local persistence, pending-op enqueue, hydration handoff
  - **Identity record ops** (`record.rs`, `sync_ops.rs`): DHT identity record CRUD, child record management, identity sync
  - **Validation** (`validation.rs`): username/password/PIN/DOB validators, pairing validation
- Cross-submodule calls should flow through these boundaries, not via ad-hoc direct calls between unrelated files.
- Orchestrator functions are coordination points only; avoid embedding low-level crypto/storage details directly in orchestration layers.

# Rust Coding Standards

* Hoist all `use` statements to the top of the file. No nested full paths (e.g., `std::mem::replace` or `crate::foo::bar()`) allowed inside functions or components.
* Merge `use` statements from the same root using curly braces (e.g., `use std::{iter::repeat_with, mem};`).
* Minimize variable declarations. Avoid declaring additional variables unless absolutely necessary.
* Prefer concise, idiomatic Rust.
* Leverage modern Dioxus error handling: Use `?` with `Ok(())` in closures (event handlers, async tasks) and `?` in component bodies to bubble errors to the nearest `ErrorBoundary`. Prefer a global `ErrorBoundary` for generic error handling to keep child components clean.
* **Inline error signals for user-facing validation**: For predictable failures (wrong password, no QR found, invalid input), use a local `use_signal` with inline `text-error` display — do not bubble these to `ErrorBoundary`. Reserve `ErrorBoundary` / `throw_error` for unexpected or unrecoverable errors only.
* **Interactive internal failures** (submit/click/typing flows) should surface immediately near the active input/control with a user-safe message; keep full technical detail in logs.
* **Background non-fatal failures** should use `storage::background_errors::{spawn_report, report_nonfatal}` so they become visible in the Activity modal (`BACKGROUND_ERRORS`) and not logs-only.
* **`thiserror` vs `anyhow` split**: Use `thiserror` enums in domain modules when callers branch on error kinds (validation/auth/pairing/schema-fallback paths). Use `anyhow` at orchestration boundaries where errors are only propagated with context.
* **No error-string control flow**: Do not branch on `e.to_string().contains(...)`. Prefer matching typed error variants; convert typed errors to user-safe strings only at UI boundaries.

## Clippy Strictness

This project enforces very strict clippy lints. All new code must comply:

* `nursery` and `pedantic` = **deny** (priority -1)
* `unwrap_used`, `expect_used`, `panic`, `string_slice` = **deny**
* `unsafe_code` = **deny** (Rust-level)
* Allowed exceptions (with rationale):
* `future_not_send` — client-only Dioxus app, futures run on single-threaded runtime
* `large_futures` — Veilid internal types produce 36+ KB futures, unavoidable
* `volatile_composites` — false positive with Veilid's crypto types

## Temporary Testing Policy (Greenfield Phase)

Until this section is removed, treat the project as a no-new-tests phase:

* Do **not** add new unit/integration tests by default.
* Do **not** require TDD or failing-test-first workflows unless explicitly requested by the user.
* Verify changes with build/lint/runtime checks instead:
  * `cargo check`
  * `cargo clippy -- -D warnings`
  * `dotenvx run -- ~/.cargo/bin/dx build --platform macos`
  * `dotenvx run -- ~/.cargo/bin/dx build --platform web` (when web behavior is touched)
* For behavior changes, provide concise manual verification steps in notes.
* Only add tests when the user explicitly asks for tests, or when extending an existing test suite already present for the target area.

## Dead Code Policy

When dead code is discovered during code review:

1. **Wire it up** — If the code provides utility (batch operations, optimizations), find places to use it
2. **Delete it** — If the code was added prematurely for optimization that isn't needed, remove it
3. **Never use `#[allow(dead_code)]`** — This hides the problem instead of solving it

**Rationale**: Dead code increases maintenance burden and cognitive load. Either use it or delete it.

## Non-Fatal Error Handling

For secondary operations that should not fail the primary flow, try to see if we can bubble up the error first. Otherwise, use explicit logging instead of silent `let _ =`:

```rust
if let Err(e) = result {
    warn!("Secondary operation failed: {e}");
}
```

Apply to: `save_local`, `persist_and_sync`, `open_dht_record`, `watch_dHT_values`, `move_to_dead_letter`, and other non-critical ops. Retain `let _ =` only for true fire-and-forget cleanup (shutdown, delete cascade, platform FFI).

## Cross-Platform Time

`std::time::Instant` and `std::time::SystemTime::now()` **panic on WASM** (`wasm32-unknown-unknown`). Use these helpers from `helpers/async_utils.rs` instead:

* `now_epoch_millis()` → `u64` milliseconds since Unix epoch (uses `js_sys::Date::now()` on WASM, `SystemTime` on native)
* `now_epoch_secs()` → `u64` seconds since Unix epoch

Only use `Instant` or `SystemTime::now()` inside `#[cfg(not(target_arch = "wasm32"))]` blocks.

# Dioxus Dependency

Key deps are git-based: `dioxus` (with `router`), `manganis`, `veilid-core`, `recapn`. See `Cargo.toml` for exact revisions.

Platform features: `default = ["mobile"]`, plus `web` and `desktop`. The `desktop` feature uses Dioxus desktop (webview-based rendering). The `mobile` feature uses Dioxus mobile (webview-based rendering for iOS/Android). Each feature gates the Dioxus renderer and Veilid backend (`default-wasm` vs `default-tokio`).

This project is client-side only. Do not introduce SSR/fullstack/server-function patterns unless explicitly requested.

# Dioxus Practices

Follow current Dioxus patterns used in docs and repo examples:

* Prefer `use_signal`, `use_memo`, `use_effect`, and `use_resource` for state and async data.
* Keep `#[component]` functions simple and use `?` in component bodies when falling through to an `ErrorBoundary`.
* Use `asset!` and `document::Stylesheet` for styles and static assets.
* For async data in this client-only app, prefer `use_resource` and browser/client APIs.

---

# Serialization with recapn (Cap'n Proto)

Schemas in `src/schemas/*.capnp`, compiled via `recapnc` in `build.rs`. Generated code included via `include!` from `OUT_DIR` in `src/models/mod.rs`.

Models use `pack`/`unpack` from `helpers/capnp.rs`. See `src/user/model.rs` for the canonical pattern. Use packed encoding for storage. Read text with `.get().as_str()?`, set with `.set_str()`.

---

# UI Conventions

UI-specific conventions were moved to [docs/ui-conventions.md](docs/ui-conventions.md) to keep this file focused on high-signal execution guidance.

Keep these high-priority rules in mind:

* Prefer static, directly-detectable Tailwind class names (avoid dynamic class-string construction).
* Prefer native HTML/CSS state (`:checked`, `<details>`, validity selectors) over per-element Rust signal toggles for visual-only state.
* Keep page-level sizing aligned with the `CenteredPage` convention documented in [docs/ui-conventions.md](docs/ui-conventions.md#page-text-sizing-convention).

---

# DHT Sync & Device Pairing

Keep these operational invariants in mind:

* Durable data is **always local-first**: save local → enqueue `PendingOperation` → background drain loop → DHT.
* The queue uses **lane-based parallel execution** for all local users, prioritizing the active user first. Per-lane ordering preserved, cross-lane concurrent. Retries back off and dead-letter (store-first) after max attempts.
* Squashable queue ops keep a **fresh `id` + `sequence_number` on every enqueue**; dedup atomically points at the newest owner, the drain loop re-checks currentness before dispatch, stale DLQ retries never overwrite a newer pending owner, and failed stale-row cleanup is tombstoned durably so restart cannot silently resurrect discarded residue.
* `PendingOperation` supports dynamic `OpType::Model(model_id)` IDs. Runtime interning intentionally leaks for stable `&'static str` identity; assume bounded model-ID cardinality. Soft guardrail: one-time warning at 256 distinct dynamic IDs + debug-build `debug_assert!`.
* Pairing flow: existing device explicitly generates QR/PIN, new device submits PIN+password, superseded pairing tasks clear any staged local commit before remember-me/store-user/hydration side effects can apply, the winning admission path awaits those staged effects inline before returning, same-identity re-pairing reuses the existing local account ID before hydrating identity + conversations from DHT, hydration shares one bounded DHT-read budget across member-head/archive pulls, and canonical share URLs now use `https://oo-app.pages.dev/p/{payload}` / `https://oo-app.pages.dev/c/{username}/{dht_key}` while legacy fragment links remain readable during rollout.
* Peer signaling (`app_message`) is fast and ephemeral; DHT remains the durability path for offline peers.
* Conversation state is SMPL-record based with per-member feed subkeys and owner subkeys for manifest/roster/key-ring. When a member's head page overflows, `sync_conv_feed` triggers archive rotation into per-member DFLT(16) child records that chain when full; first-overflow allocation stages the archive key locally until the frozen page + index commit succeeds, rollover retries reuse a published `next_archive_key`, and `ConvArchiveSync` is the queue `OpType` for archive writes. Invite delivery uses a sender-proved `ConversationInvite` / `ConversationInviteAck` loop so `ConvInviteSignal` keeps retrying until durable receipt. Invite acceptance and cold-open entry hydrate current head pages first, then backfill archive history in a session-scoped task; full hydration still follows archive chains to reconstruct history and now surfaces corrupt archive indexes explicitly.

For details, read:

* [docs/sync-pipeline.md](docs/sync-pipeline.md)
* [docs/dht-architecture.md](docs/dht-architecture.md)
* [docs/watch-system.md](docs/watch-system.md)
* [docs/peer-signaling.md](docs/peer-signaling.md)

## Deep-Dive Documentation

For architectural details beyond this summary, see `docs/`:

* **[docs/dht-architecture.md](docs/dht-architecture.md)** — Identity subkey map, child record registry, SMPL conversation layout, encryption pipeline
* **[docs/sync-pipeline.md](docs/sync-pipeline.md)** — Offline-first sync queue, IdentityContext dispatch, retry/DLQ
* **[docs/watch-system.md](docs/watch-system.md)** — DHT ValueChange watches, ConversationManager lifecycle, change dispatcher
* **[docs/peer-signaling.md](docs/peer-signaling.md)** — PeerSignal wire format, private route lifecycle, group-aware delivery
* **[docs/concurrency.md](docs/concurrency.md)** — Session epoch guard, store locks, spawn patterns, GlobalSignal safety
* **[docs/compression.md](docs/compression.md)** — Versioned zstd, dictionary training pipeline, cross-device dictionary sync
* **[docs/ui-conventions.md](docs/ui-conventions.md)** — Tailwind/DaisyUI guidance, CSS-first interaction patterns, and page sizing convention

See also: [README.md](README.md) for quick start, features, global signals, and project structure tree.

# Async Task Conventions

## Spawn Patterns

Three primary spawn patterns, designed for simplicity and safety:

| Pattern | Import | When to use |
|---------|--------|-------------|
| `spawn` | `use crate::helpers::spawn` | **The default**. Used for all async tasks, including those that access Dioxus signals. Safe on all platforms. |
| `spawn_blocking` | `use crate::helpers::spawn_blocking` | **CPU-bound tasks only**. Use for hashing, compression, or complex math. Offloads to background on native; runs inline on WASM. |
| `spawn_session_scoped` | `use crate::session::epoch::spawn_session_scoped` | **Session-scoped tasks**. Auto-cancels when the user session changes (login/logout). |

### Rules

- **`spawn`** — use for almost everything. It automatically uses the Dioxus runtime which is safe for `GlobalSignal` and component state.
- **`spawn_blocking`** — use ONLY for operations that would freeze the UI thread (Argon2, Zstd level 22). 
- **Prefer `spawn` over `tokio::spawn`** — our unified `spawn` abstraction prevents "outside of runtime" panics on native devices.
- On native targets, `tokio::spawn` should be avoided unless the task is pure async I/O and performance is absolutely critical, but even then, `spawn` is safer.

### Global Signals (require Dioxus runtime)

See `README.md § Global Signals` for the full signal table. All `GlobalSignal`s **cannot** be accessed from `tokio::spawn` — always use `spawn` from `crate::helpers::spawn` instead. Key signals: `USER`, `SESSION`, `NAV_BAR_ITEMS`, `LAST_ACTIVE_ROUTE`, `THEME`, `NETWORK_STATUS`, `CONVERSATION_META`, `CONVERSATION_LIST_VERSION`, `SYNC_STATUS`, `TRAINING_STATUS`, `UPGRADE_STATUS`, `HYDRATION_STATUS`, plus UI-local `SHOW_ACTIVITY_MODAL` (`components/overlays/mod.rs`). Use `SessionGuard::commit()` as the preferred way to guard signal writes in async tasks — it ensures writes are skipped if the session has changed.

# Logging

Use Dioxus's built-in logger via `dioxus::logger::tracing::{info, warn, error, debug}`. **Never** use `eprintln!`/`println!` or import `tracing` directly. Log levels: `DEBUG` in dev, `INFO` in release. On Web → browser console; on native → `tracing-subscriber`; Android → logcat; iOS → oslog.

# Clone Avoidance Guidelines

**Prefer references over cloning unless ownership transfer is required.** Use `&str` over `String`, `&[u8]` over `Vec<u8>`. Use `Arc<str>` for frequently-cloned strings (usernames, IDs). `User.username` and `User.dht_key` are `Arc<str>` — use `username()` for `&str`, `dht_key_arc()` for `Arc<str>`. Runtime map keys (`CONVERSATION_META`, `ConversationManager`, `ROUTE_CACHE`, `change_dispatcher`) use `Arc<str>` — avoid `.to_string()` for map keys; prefer `Arc::from(s)` or `.into()`.

When cloning is appropriate: sending across async boundaries (`spawn`), releasing `GlobalSignal` read guards before `.await`, serialization, Veilid API (`RecordKey`, `KeyPair`).

**Crate-specific patterns:**
* **veilid-core**: Use sync `CryptoSystemGuard` (via `crypto!` macro or `crypto_system!`) for AEAD, hashing, key generation — takes `&[u8]` not owned `Bytes`. Only use async guard for operations that may block.
* **bytes**: `Bytes::from(vec)` is zero-copy; `Bytes::copy_from_slice(&[u8])` copies. Prefer `Vec<u8>` → `.into()` when you already own the data.
* **autosurgeon**: Only supports `String` for `Reconcile`/`Hydrate` — cannot use `Arc<str>` in CRDT models.
* **zeroize**: Wrap password hashes in `Zeroizing<String>` for auto-zeroization on drop. Manual `.zeroize()` for `Vec<u8>` plaintext buffers.
* **session_crypto**: Uses `HashMap<Arc<str>, SessionCrypto>` — lookups accept `&str` via `Borrow<str>` impl.

# Migration Architecture

All serialized data has a `[schema_version: u32 LE][payload]` header. To add a schema version: add field to `.capnp` schema (next available number, never reuse), bump `CURRENT_VERSION` in model, register migration in `storage/migration.rs`. CRDT fields (automerge) are backward compatible for additions. See `src/user/model.rs` for the canonical pattern.

# Nightly Features

This project uses nightly Rust (1.96.0+). Required features:

```rust
#![cfg_attr(target_arch = "wasm32", feature(try_blocks))]  // try { } blocks — WASM only
```

# context-mode — MANDATORY routing rules

You have context-mode MCP tools available. These rules are NOT optional — they protect your context window from flooding. A single unrouted command can dump 56 KB into context and waste the entire session.

## BLOCKED commands — do NOT attempt these

### curl / wget — BLOCKED
Any shell command containing `curl` or `wget` will be intercepted and blocked by the context-mode plugin. Do NOT retry.
Instead use:
- `context-mode_ctx_fetch_and_index(url, source)` to fetch and index web pages
- `context-mode_ctx_execute(language: "javascript", code: "const r = await fetch(...)")` to run HTTP calls in sandbox

### Inline HTTP — BLOCKED
Any shell command containing `fetch('http`, `requests.get(`, `requests.post(`, `http.get(`, or `http.request(` will be intercepted and blocked. Do NOT retry with shell.
Instead use:
- `context-mode_ctx_execute(language, code)` to run HTTP calls in sandbox — only stdout enters context

### Direct web fetching — BLOCKED
Do NOT use any direct URL fetching tool. Use the sandbox equivalent.
Instead use:
- `context-mode_ctx_fetch_and_index(url, source)` then `context-mode_ctx_search(queries)` to query the indexed content

## REDIRECTED tools — use sandbox equivalents

### Shell (>20 lines output)
Shell is ONLY for: `git`, `mkdir`, `rm`, `mv`, `cd`, `ls`, `npm install`, `pip install`, and other short-output commands.
For everything else, use:
- `context-mode_ctx_batch_execute(commands, queries)` — run multiple commands + search in ONE call
- `context-mode_ctx_execute(language: "shell", code: "...")` — run in sandbox, only stdout enters context

### File reading (for analysis)
If you are reading a file to **edit** it → reading is correct (edit needs content in context).
If you are reading to **analyze, explore, or summarize** → use `context-mode_ctx_execute_file(path, language, code)` instead. Only your printed summary enters context.

### grep / search (large results)
Search results can flood context. Use `context-mode_ctx_execute(language: "shell", code: "grep ...")` to run searches in sandbox. Only your printed summary enters context.

## Tool selection hierarchy

1. **GATHER**: `context-mode_ctx_batch_execute(commands, queries)` — Primary tool. Runs all commands, auto-indexes output, returns search results. ONE call replaces 30+ individual calls.
2. **FOLLOW-UP**: `context-mode_ctx_search(queries: ["q1", "q2", ...])` — Query indexed content. Pass ALL questions as array in ONE call.
3. **PROCESSING**: `context-mode_ctx_execute(language, code)` | `context-mode_ctx_execute_file(path, language, code)` — Sandbox execution. Only stdout enters context.
4. **WEB**: `context-mode_ctx_fetch_and_index(url, source)` then `context-mode_ctx_search(queries)` — Fetch, chunk, index, query. Raw HTML never enters context.
5. **INDEX**: `context-mode_ctx_index(content, source)` — Store content in FTS5 knowledge base for later search.

## Output constraints

- Keep responses under 500 words.
- Write artifacts (code, configs, PRDs) to FILES — never return them as inline text. Return only: file path + 1-line description.
- When indexing content, use descriptive source labels so others can `search(source: "label")` later.

## ctx commands

| Command | Action |
|---------|--------|
| `ctx stats` | Call the `stats` MCP tool and display the full output verbatim |
| `ctx doctor` | Call the `doctor` MCP tool, run the returned shell command, display as checklist |
| `ctx upgrade` | Call the `upgrade` MCP tool, run the returned shell command, display as checklist |
