When installing any tool or dependency, ALWAYS search the internet for the latest version first. Do not rely on stale snippets or outdated documentation.

# Documentation & Code Lookup Preference

**ALWAYS prefer checking the library source code first** when understanding APIs or behavior:
1. For Dioxus: Check `dioxus/packages/` in the git repo for actual implementation
2. For Veilid: Check `veilid-core/src/` in the crate for actual API signatures
3. For other dependencies: Check `crates.io` latest version, then `docs.rs`, then source

When docs conflict with code, **code wins**. Official examples in the repository take precedence over written documentation.

You are an expert [Dioxus](https://dioxuslabs.com/learn) assistant. Prefer the latest official docs and repository examples over stale snippets.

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

# Project Overview

This is a local-first, decentralized, peer-to-peer, distributed, agentic, reactive AI platform built with Dioxus. The application features:

* User authentication with password/PIN/biometric verification
* Decentralized identity management via Veilid DHT
* Cross-device synchronization using Cap'n Proto serialization
* Multi-platform support (Web, Desktop, Mobile)
* Advanced UI with Tailwind CSS, DaisyUI, and custom plugins

# Veilid Integration

This project uses [Veilid](https://veilid.com) as its decentralized networking and storage foundation with automatic zstd compression at level 22.

## Core Architecture

* **DHT Storage**: DFLT(16) identity records with subkeys for profile, security, app state, encrypted keypair, and pointers to child records; child records (e.g. DFLT(1) for TOTP) hold feature-specific data
* **Registry Pattern**: Subkey 4 acts as a dynamic `Registry` (Automerge map of `feature_id -> record_key`) enabling near-infinite growth beyond the top-level record's 8KB limit.
* **Local Storage**: Veilid TableDB with automatic zstd compression
* **Conflict Resolution**: Automerge CRDTs via autosurgeon for cross-device syncing
* **Security**: End-to-end AEAD encryption. Identity records use password-derived secrets (Argon2 with `OO_APP_PEPPER`). Conversation records use a per-conversation symmetric key distributed via DH-wrapped key ring (manifest subkey 2).
* **Pipeline**: All data → ZSTD compression (level 22, trained dictionary) → AEAD encryption → storage. Automerge CRDTs for conflict-free sync.

## DHT Record Structure

See `README.md § DHT Record Structure` for the full subkey map (0–15).

**Coding rules:** Each subkey is independently encrypted and compressed. Features resolve child record keys via `identity::record::resolve_child_key_for::<T>()`. New features must claim the next available subkey and update both README.md and this file. `FeatureId` is a string-based newtype (`struct FeatureId(pub Arc<str>)`) — not an enum.

Subkey 8 carries the active route blob for direct `app_message` delivery.

## Key Components

| File | Purpose |
|------|---------|
| `veilid/core/api.rs` | Veilid API singleton lifecycle (`get_veilid_api`, `veilid_shutdown`) |
| `veilid/core/updates.rs` | Veilid update callback, attachment handler |
| `veilid/config.rs` | Platform-specific Veilid data directory |
| `veilid/startup.rs` | Pre-network initialization (compression + samples) |
| `veilid/store.rs` | Generic DHT CRUD (compress + encrypt; encrypt-only variants for dict blobs); `reconcile_write` / `reconcile_write_open` helpers for Automerge DHT writes (load → reconcile → store) |
| `veilid/table_store.rs` | Local key-value storage with compression + handle caching |
| `veilid/sync_manager.rs` | DHT record open/close lifecycle with timeout |
| `veilid/dict_sync.rs` | DHT dictionary synchronization (subkeys 5–6: meta + blob) |
| `veilid/change_dispatcher.rs` | Coalescing dispatcher for DHT `ValueChange` events (dedup + concurrency limiting) |
| `identity/record.rs` | Identity-specific layer with automerge; child record management |
| `identity/watcher.rs` | DHT ValueChange watcher for identity record updates |
| `identity/context.rs` | Identity sync context (`sync_subkey`, `sync_child`, `sync_pointers`, `write_keypair`, `publish_dicts`) |
| `identity/models.rs` | CRDT types — `Reconcile` + `Hydrate` via autosurgeon |
| `chat/invite.rs` | Conversation invite/join handlers |
| `chat/signal.rs` | `PeerSignal` enum + wire format, route lifecycle, `send_signal()`, `publish_local_route()`, `handle_app_message()` dispatch |
| `chat/record.rs` | SMPL conversation record CRUD + conv sync functions (`sync_conv_feed`, `sync_conv_manifest`, `sync_conv_roster`, `sync_conv_key_ring`); `ConvSyncCtx` bundles preamble state (`record_key`, `conv`, `secret`); `hydrate_conversation` / `hydrate_all_conversations` for new-device pairing |
| `chat/watcher.rs` | DHT ValueChange watcher for SMPL conversation record changes |
| `chat/hooks.rs` | `use_chat_store` hook: messages, typing, send/watch lifecycle (cached peer keys, group-aware signaling) |
| `chat/chat_helpers.rs` | Contact input parsing, `add_contact_from_input` flow |
| `chat/manifest.rs` | Conversation manifest + roster models (ConversationManifest, ConversationRoster, MemberEntry) |
| `chat/manifest.rs` | Conversation key ring (ConversationKeyRing, KeyRingEntry) + conversation key cache |
| `chat/feed.rs` | Participant feed + message page models within SMPL record (ParticipantFeedMeta, MessagePage, FeedMessage) |
| `chat/local_store.rs` | Local conversation storage and caching |
| `chat/manager.rs` | Conversation manager (HashSet) + DHT watch lifecycle (watch/unwatch/renew/reestablish/cancel) |
| `chat/conversation.rs` | Conversation model, ConversationIndex, `mutate_entry` helper |
| `chat/contact.rs` | Contact management and resolution |
| `sync/queue.rs` | Multi-user background drain loop with active-user prioritization, retry, and DLQ |
| `sync/pending_ops.rs` | Queue persistence with dedup indexes and dead letter queue |
| `sync/orchestrator.rs` | Network-change `Notify` for background tasks |
| `sync/model.rs` | `SyncModel` trait — unified model trait for local-first DHT-synced data |
| `sync/storage.rs` | Generic storage ops (`load_local`, `save_local`, `load_from_dht`, `sync_to_dht`, `pull_and_merge`) for `SyncModel` types |
| `sync/handler.rs` | Dynamic handler registry (replaces `execute_operation` match arm in `queue.rs`) |
| `sync/mutate.rs` | Unified mutation API: `mutate()` (lock→load→closure→save→enqueue) and `load()` |
| `sync/init.rs` | Handler registration — all core op types registered at startup |
| `compression/codec.rs` | Versioned zstd with single trained dictionary (Structured + Plain domains) |
| `compression/trainer.rs` | Background dictionary training (1hr min interval) |
| `compression/recompression.rs` | Migrate old-version compressed data |
| `compression/samples.rs` | Sample collection for dictionary training |
| `compression/patterns.rs` | Pattern extraction (n-grams, emojis, templates) |
| `compression/training_queue.rs` | Training queue persistence + CRDT sync for cross-device dictionary learning |
| `router/helpers.rs` | Route persistence (`route_update_config`, `persist_nav_order`) |
| `router/nav_item.rs` | `NavItemData` + `NavItemId` enum, static `NAV_ITEMS` array |
| `helpers/session.rs` | Session epoch guard, `SessionGuard`, `spawn_session_scoped` — stale async task cancellation |
| `helpers/store_lock.rs` | Per-key async mutex for serializing local record mutations |
| `helpers/user_ctx.rs` | `UserCtx` — lightweight user identity snapshot from `USER` signal (`try_current`, `storage_key`, `enqueue`). Domain layers self-resolve user context internally instead of receiving it as a parameter. |
| `helpers/hooks.rs` | Reusable Dioxus hooks (countdown timer) |
| `helpers/network.rs` | Network status monitoring (`NetworkStatus` type, offline-aware utilities) |

# Project Structure

See `README.md § Project Structure` for the full annotated directory tree.

Key directories for coding context:

| Directory | What lives here |
|-----------|----------------|
| `src/router/` | Route enums (`AuthRoute`, `OnboardingRoute`, `Route`), nav layout, route persistence |
| `src/components/` | UI components grouped by domain: `auth/`, `settings/`, `features/`, `shared/`, `overlays/` |
| `src/chat/` | Chat domain: conversation records, manifest/feed models, hooks, watchers, invite, signaling, contact management, local store, watch lifecycle, conv sync |
| `src/identity/` | Identity domain: DHT identity record sync, CRDT models, identity watcher, identity sync context |
| `src/sync/` | Sync pipeline: pending ops, drain loop, network-change orchestrator, `SyncModel` trait, handler registry, unified mutation API |
| `src/helpers/` | Non-UI logic: `crypto/`, `platform/`, `sync/`, `validation/`, plus standalone utils (chat helpers moved to `src/chat/`) |
| `src/models/` | Data models: `user/` (sub-structs: `UserIdentity`, `EncryptedKeypair`, `UserProfile`, `UserSecurity`, `UserRuntime`; `Packable` trait), `totp.rs`, `pending_operation.rs` (chat models merged into `src/chat/`, sync models into `src/identity/`) |
| `src/compression/` | zstd codec, dictionary training, sample collection, pattern extraction, recompression |
| `src/veilid/` | Veilid DHT layer: API lifecycle (`core/`), DHT store, table store, sync manager, dict sync |
| `src/schemas/` | Cap'n Proto `.capnp` schema files (compiled via `build.rs`) |
| `landing/` | Astro static site for `oo-app.pages.dev` — contact invite, pairing redirect, marketing |
| `src/bin/` | Sample generator binary (`sample_generator.rs`) for dictionary training data |

# Rust Coding Standards

* Hoist all `use` statements to the top of the file. No nested full paths (e.g., `std::mem::replace` or `crate::foo::bar()`) allowed inside functions or components.
* Merge `use` statements from the same root using curly braces (e.g., `use std::{iter::repeat_with, mem};`).
* Minimize variable declarations. Avoid declaring additional variables unless absolutely necessary.
* Prefer concise, idiomatic Rust.
* Leverage modern Dioxus error handling: Use `?` with `Ok(())` in closures (event handlers, async tasks) and `?` in component bodies to bubble errors to the nearest `ErrorBoundary`. Prefer a global `ErrorBoundary` for generic error handling to keep child components clean.
* **Inline error signals for user-facing validation**: For predictable failures (wrong password, no QR found, invalid input), use a local `use_signal` with inline `text-error` display — do not bubble these to `ErrorBoundary`. Reserve `ErrorBoundary` / `throw_error` for unexpected or unrecoverable errors only.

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
  * `dotenvx run -- ~/.cargo/bin/dx build --platform desktop`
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

Platform features: `default = ["mobile"]`, plus `web`, `desktop`. Each feature gates the Dioxus renderer and Veilid backend (`default-wasm` vs `default-tokio`).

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

Models use `pack`/`unpack` from `helpers/capnp.rs`. See `src/models/user/mod.rs` for the canonical pattern. Use packed encoding for storage. Read text with `.get().as_str()?`, set with `.set_str()`.

---

# Tailwind CSS (Current Best Practices)

Reference: [Tailwind CSS Documentation](https://tailwindcss.com)

Current Tailwind is CSS-first. Prefer configuring in CSS and avoid legacy `tailwind.config.js` unless migrating old code.

## Setup

See `tailwind.css` for the full config. Key plugins: `@tailwindcss/typography`, `daisyui` (`bumblebee` light + `bumblebee-dark` OLED dark theme with `--prefersdark`), `@iconify/tailwind4` (line-md, heroicons). Source scanning: `@source "./src/**/*.{rs,html,css}"`. Font: IBM3270 monospace family. Theme preference (`"system"` / `"light"` / `"dark"`) stored in `THEME` global signal, persisted in `AppState`, and synced across devices via DHT.

## Guidance

* Use `@import "tailwindcss";` not legacy `@tailwind base/components/utilities`.
* Keep class names statically detectable — no dynamic class strings from partial strings.
* Use `@source` when classes come from external folders or generated strings.
* Use `@iconify/tailwind4` for icons (`icon-[line-md--alert-circle-twotone-loop]`).
* Use the important suffix syntax (`class="font-bold!"`) when needed.
* Use `prose` class (from `@tailwindcss/typography`) for text-heavy containers.

---

# DaisyUI (Current Best Practices)

Reference: [DaisyUI Documentation](https://daisyui.com)

* Configure via CSS `@plugin` blocks, not JS config.
* Switch themes via `data-theme`, not arbitrary class names.
* Prefer semantic tokens (`primary`, `base-*`, `info`) for cross-theme consistency.
* Prefer semantic radius (`rounded-box`, `rounded-field`, `rounded-selector`).
* Avoid `@apply` for DaisyUI modifier classes; use component structure and theme tokens.
* Let `prose` handle heading sizes — don't add manual `text-2xl`, `font-bold` inside `prose`.

---

# Native CSS & HTML First

Prefer native browser capabilities over Rust-side UI state management. Reserve Dioxus signals for business logic and async state only.

## Patterns to prefer

* **Hidden checkbox + `:checked` + sibling/descendant selectors** for show/hide toggles, popups, and animation triggers (e.g., `peer-checked:`, `#id:checked ~ *`).
* **HTML `<details>`/`<summary>`** for accordions and collapsible sections.
* **Radio inputs** for mutually-exclusive accordion steps (DaisyUI `collapse` with `name` group).
* **CSS `::before`/`::after` with `:has()`** for conditional indicators (e.g., checkmarks on completed steps).
* **`:valid`/`:invalid`/`:placeholder-shown`** and `pattern`/`required` attributes for form validation hints.
* **CSS `@keyframes` + class toggles** for animations — drive the class via a checkbox or a single shared signal, not per-element signals.
* **Tailwind inline classes** in RSX for styling. Only use `overrides.css` when DaisyUI `@layer` specificity makes Tailwind utilities ineffective.

## When Rust signals are appropriate

* Async operation state (loading spinners, fetch results).
* Business logic derived from server/DB responses.
* Drag-and-drop reorder logic (DOM manipulation CSS cannot do).
* Cross-component shared state via Context API.

## Anti-patterns to avoid

* Per-element boolean signals purely for CSS class toggling — use a single parent-level class or checkbox instead.
* Rust `format!` to conditionally build class strings for visual state — prefer CSS selectors that react to HTML state.
* `use_signal` for show/hide when a checkbox + `peer-checked:` or `<details>` would suffice.

---

# Page Text Sizing Convention

All full-page content rendered inside `CenteredPage` must follow a consistent text sizing pattern to keep the UI compact and uniform across screens.

## Standard pattern

```rust
rsx! {
    CenteredPage {
        div { class: "w-full max-w-md text-xs",
            h1 { class: "text-base font-bold text-center mb-4", "Page Title" }
            // … page content inherits text-xs …
        }
    }
}
```

## Rules

* **Outer wrapper**: Always include `text-xs` on the `w-full max-w-md` wrapper div. This sets the compact base size for the entire page.
* **Page heading (`h1`)**: Use `text-base font-bold` — never `text-xl` or larger.
* **Section headings (`h2`)**: Use `text-sm font-semibold` — never `card-title` (DaisyUI's `card-title` overrides `text-xs` inheritance with its own ~1.25rem size).
* **Body text**: Let it inherit `text-xs` from the wrapper. Use `text-sm` only when intentional emphasis is needed.
* **Inputs/buttons**: Use `-sm` size variants (`input-sm`, `btn-sm`) for consistency.
* **DaisyUI `card-title`**: Avoid inside `text-xs` pages — it injects its own larger font size, breaking the compact layout. Use `text-sm font-semibold` instead.

---

# DHT Sync & Device Pairing

* **Unified sync pipeline**: All mutations follow: save local → enqueue `PendingOperation` → background drain loop → DHT. There is no immediate DHT write path.
* **Drain loop**: `sync/queue.rs` drains ops for **all local users** (not just the logged-in one), with the active user's ops prioritized first via stable sort. Builds a `DhtContext` once per operation and dispatches via the dynamic handler registry (`sync/handler.rs`). Session epoch guards are not used in the drain loop (they remain in identity watcher and UI signal updates).
* **Retry & DLQ**: Failed operations retry up to 5 times with backoff, then move to a dead letter queue persisted in TableDB. Dead-lettered ops are retryable from the UI.
* **`enqueue_user_sync`**: Single entry point in `models/user/sync.rs` accepting `(username, dht_key, op_type, payload)`. All user-level ops route through it.
* **`enqueue_with_target`**: For conversation-specific records, sets `target_key` on `PendingOperation` so the drain loop opens the correct DHT record.
* Pairing: existing device generates QR + 6-digit PIN → new device scans/pastes, enters PIN + password → `new_device_login` pulls from DHT.
* **Eager conversation hydration**: During new-device login, `hydrate_all_conversations` pulls ALL conversation data (key rings, manifests, rosters, message history) from DHT so the new device has a complete chat history immediately.
* Pairing copy/share semantics: **Copy** uses deep-link only (`oo://pair?data=...`); **Share** sends a bundle (QR image + multiline details containing PIN, deep link, landing link, raw payload, and remaining time).
* Add-contact copy/share semantics: **Copy** remains compact identity (`oo:username#dht_key`); **Share** sends a richer bundle (QR image + multiline details with identity + links/payload).
* Normalization alignment: pairing input accepts deep link, landing `#p/`, or raw payload; add-contact input accepts compact identity, landing `#c/`, `oo://chat?data=...`, legacy chat query, or raw `username|dht_key`.
* Native FFI follows the same pattern as biometric: `#[manganis::ffi]` + `spawn_blocking`. Plugins live in `native/apple/Sources/` and `native/android/`. Windows uses in-process `windows` crate APIs.
* Deep link scheme: `oo://pair?data=<base64url>` registered in Info.plist (`CFBundleURLTypes`).
* **Direct Peer Signaling**: Ephemeral signals (typing, read receipts, "new data" nudges) use Veilid `app_message` via private routes for ~50ms delivery. DHT writes remain the durable fallback for offline peers. Route blobs are published to identity record subkey 8 on attach/reconnect and cached locally with 5-minute TTL.
* **Privacy routing**: All DHT operations use Veilid safety routes (`with_default_safety()`) for anonymized read/write. DHT storage nodes cannot identify the requesting node.
* **Watch strategy (O(1) per conversation)**: Each conversation is a single SMPL record — one watch covers all subkeys (manifest, roster, key ring, and all member feeds). `PeerSignal::NewData{conv_key, member_subkey}` via `app_message` provides targeted single-subkey pulls for instant delivery.
* **Watch renewal**: DHT watches auto-renew when `ValueChange.count == 0` (watch expired). Subkey filtering avoids unnecessary DHT reads — only changed subkeys are fetched.
* **Roster change handling**: When a roster `ValueChange` fires, the updated manifest and roster are loaded from DHT and saved locally.
* **Ephemeral vs durable separation**: Typing indicators are `app_message`-only (no DHT persistence). Read receipts persist via DHT for cross-device sync. `ConversationMetaSnapshot` tracks `typing_at` + `typers_count` for group-safe typing (one peer's `StopTyping` won't cancel another's indicator), `read_up_to`/`read_at` for read receipts, and `last_feed_update` to trigger UI refreshes when new messages are merged.
* **Conversation architecture (SMPL)**: Single `DHTSchema::smpl(3, members)` record per conversation — 3 owner subkeys (0 manifest, 1 roster, 2 key ring) + 2 subkeys per member (feed meta, head page). 1:1 is a 2-member group — no special case. Messages live in participant-owned subkeys within the SMPL record. Clients merge all active feeds locally by timestamp.
* **Conversation key model (group-first AEAD)**: Owner generates a random `SharedSecret` per conversation. The key is wrapped (AEAD-encrypted) per-member using DH key exchange and stored as a `ConversationKeyRing` in owner subkey 2 (plain-compressed, no AEAD — the wrapping IS the encryption). Each member unwraps via `dh(my_secret, owner_public)`. All conversation subkeys (manifest, roster, feeds, head pages) are encrypted with this single conversation key, enabling any member to decrypt any subkey.
* **Conversation key cache**: Unwrapped conversation keys are cached in the unified `oo_conversations` TableDB (inside `LocalConversation.conv_key_bytes`). Recovery path: if cache is empty, the key ring is loaded from local storage and re-unwrapped.
* **Conversation records**: Created with `DHTSchema::smpl` (multi-writer). The owner's identity keypair owns the record; each member is added as a SMPL member with their own 2-subkey range for writing feed meta and head page data.
* **Chat OpTypes**: `ConvFeedSync` (write head page + feed meta to member's subkeys in SMPL record), `ConvManifestSync` (write manifest owner subkey), `ConvRosterSync` (write roster owner subkey), `ConvKeyRingSync` (write key ring owner subkey). All dispatched via `IdentityContext` + `chat::record` functions.
* Error handling: bubble with `?`; use `.context()` only to convert `Option` → `Result`.

## Deep-Dive Documentation

For architectural details beyond this summary, see `docs/`:

* **[docs/dht-architecture.md](docs/dht-architecture.md)** — Identity subkey map, child record registry, SMPL conversation layout, encryption pipeline
* **[docs/sync-pipeline.md](docs/sync-pipeline.md)** — Offline-first sync queue, IdentityContext dispatch, retry/DLQ
* **[docs/watch-system.md](docs/watch-system.md)** — DHT ValueChange watches, ConversationManager lifecycle, change dispatcher
* **[docs/peer-signaling.md](docs/peer-signaling.md)** — PeerSignal wire format, private route lifecycle, group-aware delivery
* **[docs/concurrency.md](docs/concurrency.md)** — Session epoch guard, store locks, spawn patterns, GlobalSignal safety
* **[docs/compression.md](docs/compression.md)** — Versioned zstd, dictionary training pipeline, cross-device dictionary sync

See also: [README.md](README.md) for quick start, features, global signals, and project structure tree.

# Async Task Conventions

## Spawn Patterns

Three primary spawn patterns, designed for simplicity and safety:

| Pattern | Import | When to use |
|---------|--------|-------------|
| `spawn` | `use crate::helpers::spawn` | **The default**. Used for all async tasks, including those that access Dioxus signals. Safe on all platforms. |
| `spawn_blocking` | `use crate::helpers::spawn_blocking` | **CPU-bound tasks only**. Use for hashing, compression, or complex math. Offloads to background on native; runs inline on WASM. |
| `spawn_session_scoped` | `use crate::helpers::session::spawn_session_scoped` | **Session-scoped tasks**. Auto-cancels when the user session changes (login/logout). |

### Rules

- **`spawn`** — use for almost everything. It automatically uses the Dioxus runtime which is safe for `GlobalSignal` and component state.
- **`spawn_blocking`** — use ONLY for operations that would freeze the UI thread (Argon2, Zstd level 22). 
- **Prefer `spawn` over `tokio::spawn`** — our unified `spawn` abstraction prevents "outside of runtime" panics on native devices.
- On native targets, `tokio::spawn` should be avoided unless the task is pure async I/O and performance is absolutely critical, but even then, `spawn` is safer.

### Global Signals (require Dioxus runtime)

See `README.md § Global Signals` for the full signal table. All `GlobalSignal`s **cannot** be accessed from `tokio::spawn` — always use `spawn` from `crate::helpers::spawn` instead. Key signals: `USER`, `PENDING_USER`, `NAV_BAR_ITEMS`, `LAST_ACTIVE_ROUTE`, `THEME`, `NETWORK_STATUS`, `CONVERSATION_META`. Use `SessionGuard::commit()` as the preferred way to guard signal writes in async tasks — it ensures writes are skipped if the session has changed.

# Logging

Use Dioxus's built-in logger via `dioxus::logger::tracing::{info, warn, error, debug}`. **Never** use `eprintln!`/`println!` or import `tracing` directly. Log levels: `DEBUG` in dev, `INFO` in release. On Web → browser console; on native → `tracing-subscriber`; Android → logcat; iOS → oslog.

# Clone Avoidance Guidelines

**Prefer references over cloning unless ownership transfer is required.** Use `&str` over `String`, `&[u8]` over `Vec<u8>`. Use `Arc<str>` for frequently-cloned strings (usernames, IDs). `User.username` and `User.dht_key` are `Arc<str>` — use `username()` for `&str`, `dht_key_arc()` for `Arc<str>`. Runtime map keys (`CONVERSATION_META`, `ConversationManager`, `ROUTE_CACHE`, `TYPING_META`, `change_dispatcher`) use `Arc<str>` — avoid `.to_string()` for map keys; prefer `Arc::from(s)` or `.into()`.

When cloning is appropriate: sending across async boundaries (`spawn`), releasing `GlobalSignal` read guards before `.await`, serialization, Veilid API (`RecordKey`, `KeyPair`).

**Crate-specific patterns:**
* **veilid-core**: Use sync `CryptoSystemGuard` (via `crypto!` macro or `crypto_system!`) for AEAD, hashing, key generation — takes `&[u8]` not owned `Bytes`. Only use async guard for operations that may block.
* **bytes**: `Bytes::from(vec)` is zero-copy; `Bytes::copy_from_slice(&[u8])` copies. Prefer `Vec<u8>` → `.into()` when you already own the data.
* **autosurgeon**: Only supports `String` for `Reconcile`/`Hydrate` — cannot use `Arc<str>` in CRDT models.
* **zeroize**: Wrap password hashes in `Zeroizing<String>` for auto-zeroization on drop. Manual `.zeroize()` for `Vec<u8>` plaintext buffers.
* **session_crypto**: Uses `HashMap<Arc<str>, SessionCrypto>` — lookups accept `&str` via `Borrow<str>` impl.

# Migration Architecture

All serialized data has a `[schema_version: u32 LE][payload]` header. To add a schema version: add field to `.capnp` schema (next available number, never reuse), bump `CURRENT_VERSION` in model, register migration in `helpers/migration.rs`. CRDT fields (automerge) are backward compatible for additions. See `src/models/user/mod.rs` for the canonical pattern.

# Nightly Features

This project uses nightly Rust (1.96.0+). Required features:

```rust
#![feature(try_blocks)]       // try { } blocks for error handling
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
