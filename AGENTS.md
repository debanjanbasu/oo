When installing any tool or dependency, ALWAYS search the internet for the latest version first. Do not rely on stale snippets or outdated documentation.

# Graphify Knowledge Graph (MANDATORY — use BEFORE grep/glob)

This project has a knowledge graph at `graphify-out/`. **Always prefer graphify over raw file search for architecture and relationship questions.**

## When to use graphify

| Question type | Command | Why |
|---------------|---------|-----|
| Architecture / "how does X work" | `graphify query "<question>"` | BFS/DFS traversal of extracted + inferred edges |
| Cross-module relationships | `graphify path "<A>" "<B>"` | Shortest path between two nodes |
| "What is X and what connects to it" | `graphify explain "<concept>"` | Node + neighbor summary |
| Broad architecture review / "what are the main modules" | Read `graphify-out/GRAPH_REPORT.md` | God nodes, community clusters, entry points |

## Rules

1. **For codebase questions**, prefer `graphify query/path/explain` over grep — these traverse the graph's EXTRACTED + INFERRED edges instead of scanning files. Only read `GRAPH_REPORT.md` for broad architecture review or when query/path/explain don't surface enough context.
2. **After modifying code files in this session**, run `graphify update .` to keep the graph current (AST-only, no API cost).
3. **Only fall back to grep/glob** when graphify returns no useful results or for narrow needle-in-haystack searches (specific string literals, error messages, etc.).
4. **Keep `.graphifyignore` in sync with generated/build-only paths.** In this repo graphify reads `.graphifyignore` before `.gitignore`, so graph-only exclusions for native build artifacts and other generated outputs belong there.

---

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

* User authentication with password/PIN/biometric verification, including a one-shot native biometric prompt during onboarding once a valid PIN unlocks the biometrics step
* Decentralized identity management via Veilid DHT
* Cross-device synchronization using Cap'n Proto serialization
* Activity telemetry and recovery UI (queue, DLQ, training, recompression)
* Reusable QR acquisition/share flows across pairing, contacts, and TOTP
* Multi-platform support (Web, Desktop, Mobile)
* Advanced UI with Tailwind CSS, DaisyUI, and custom plugins

# Veilid Integration

DFLT(16) identity records with subkeys for profile, security, app state, encrypted keypair, child-record pointers, and per-device route blobs. Subkey 4 is a dynamic Registry (Automerge map of `feature_id → record_key`). All data → ZSTD compression (level 22) → AEAD encryption → storage.

See `README.md § DHT Record Structure` for the full subkey map (0–15), and [docs/dht-architecture.md](docs/dht-architecture.md) for details.

**Coding rules:** Each subkey is independently encrypted and compressed. Features resolve child record keys via `user::record::resolve_child_key_for_id()`. New features must claim the next available subkey and update both README.md and this file. `FeatureId` is a string-based newtype (`struct FeatureId(pub Arc<str>)`) — not an enum.

## High-Signal Component Index

For the full annotated file map, see `README.md § Project Structure`.

| Domain | Key files |
|--------|-----------|
| App bootstrap | `app/shell.rs`, `app/startup.rs`, `app/router.rs`, `router/nav_layout*.rs` |
| Veilid DHT | `veilid/core/api.rs`, `veilid/store.rs`, `veilid/table_store.rs`, `veilid/change_dispatcher.rs` |
| User | `user/auth.rs`, `user/crypto*.rs`, `user/record*.rs`, `user/store*.rs`, `user/identity_context.rs` |
| Chat | `chat/signal/*`, `chat/record/*`, `chat/watcher*.rs`, `chat/invite*.rs`, `chat/message_send_flow*.rs`, `chat/storage/codec*.rs` |
| Sync/Storage | `sync/queue*.rs`, `sync/pending_ops/`, `storage/snapshots*.rs`, `storage/store_trait*.rs` |
| Compression | `compression/codec*.rs`, `compression/trainer.rs`, `compression/recompression.rs` |
| Platform | `platform/deep_link*.rs`, `platform/share*.rs`, `platform/qr_scanner*.rs` |
| UI | `components/auth/*`, `components/features/chat/*`, `components/overlays/activity_*` |
| Forms | `components/shared/form/*` — `use_form_field_manual`, `render_validated_*`, `FormFeedback` |

## Global State Governance

- **App-level globals** (`USER`, `NAV_BAR_ITEMS`, `LAST_ACTIVE_ROUTE`, `THEME`, `NETWORK_STATUS`, `CONVERSATION_META`) are declared in `src/main.rs`; `CONVERSATION_META` writes/reset should still flow through `chat::conversation` helper APIs.
- **Session globals** (`SESSION`) is declared in `src/session/phase.rs`; `SESSION` writes should flow through `session::phase` helper APIs.
- **Operational globals** (`SYNC_STATUS`, `TRAINING_STATUS`, `UPGRADE_STATUS`, `HYDRATION_STATUS`, `BACKGROUND_ERRORS`) are declared in `src/storage/` with domain-specific update helpers.
- **Domain-local statics/caches** stay in domain ownership (`src/chat/*`, `src/veilid/*`, `src/compression/*`, `src/user/*`) instead of moving into shared utility modules; for example, `chat::conversation` owns the chat-list invalidation token.
- **`src/user/store_device_wrap.rs`** owns the process-local `DEVICE_WRAP_KEY` cache for remember-me password-hash wrapping; it mirrors `oo_device`, uses a double-checked cache around device-table I/O, and is cleared when final-account cleanup removes device rows.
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
| `src/app/` | Root app orchestration split from `main.rs`: startup retry/init (`startup.rs`), app shell/effects (`shell.rs`), and session-aware router selection (`router.rs`) |
| `src/router/` | Route enums (`AuthRoute`, `OnboardingRoute`, `Route`), nav layout, route persistence |
| `src/components/` | UI components grouped by domain: `auth/`, `settings/`, `features/`, `shared/`, `overlays/` |
| `src/chat/` | Chat domain: `models/`, `signal/` (peer signaling), `storage/` (local store + invites), `record/` (SMPL CRUD + sync), hooks, watchers, invite |
| `src/user/` | User domain: `model.rs` (User struct), auth, password, pairing, session crypto, identity record CRUD, context, watcher, sync, validation |
| `src/session/` | Session lifecycle: `epoch.rs` (session guard, spawn_session_scoped), `phase.rs` (state machine) |
| `src/sync/` | Sync pipeline: `pending_ops/` (persistence, indexes, DLQ, cleanup), drain loop, handler registry, unified mutation API |
| `src/storage/` | Cross-domain storage: CrdtModel/DhtSubkey traits, automerge helpers, snapshots, migration, status signals |
| `src/platform/` | Platform bridges: QR scanner/rendering, native sharing, deep links, FFI boundary |
| `src/helpers/` | Cross-domain utilities: `crypto/`, `validation/`, hooks, network, store lock, async utils |
| `src/models/` | Data models: `totp.rs`, `app_state.rs`, `pending_operation.rs` |
| `src/compression/` | zstd codec, dictionary training, sample collection, recompression |
| `src/veilid/` | Veilid DHT layer: API lifecycle (`core/`), DHT store, table store, sync manager, dict sync |
| `src/schemas/` | Cap'n Proto `.capnp` schema files (compiled via `build.rs`) |
| `landing/` | Astro static site for `oo-app.pages.dev` |
| `src/bin/` | Sample generator binary (`sample_generator.rs`) for dictionary training data |
| `docs/` | Architecture docs (`dht-architecture.md`, `sync-pipeline.md`, `watch-system.md`, `peer-signaling.md`, `concurrency.md`, `compression.md`, `ui-conventions.md`) |

## Import Paths

All internal imports use canonical paths defined by `pub use` statements in each module. Use: `session::`, `storage::`, `platform::`, `user::identity_context`, `user::sync_models`.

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
  - **Store/sync ops** (`store.rs`): local persistence, pending-op enqueue, hydration handoff
  - **Identity record ops** (`record.rs`, `sync_ops.rs`): DHT identity record CRUD, child record management, identity sync
  - **Validation** (`validation.rs`): username/password/PIN/DOB validators, pairing validation
- Cross-submodule calls should flow through these boundaries, not via ad-hoc direct calls between unrelated files.
- Orchestrator functions are coordination points only; avoid embedding low-level crypto/storage details directly in orchestration layers.

# Rust Coding Standards

## Module Export Conventions

Prefer **retail exports** (`mod` + `pub use`) over **wholesale exports** (`pub mod`):

```rust
// Preferred: module private, items selectively exposed
mod internal_module;
pub use internal_module::{Item1, Item2};

// Avoid: both pub mod AND pub use (redundant)
pub mod internal_module;
pub use internal_module::{Item1, Item2};  // redundant
```

**Rule**: Hide internal module structure. Only use `pub mod` when the module path itself is the intended user-facing API (e.g., `auth::login_signup::LoginSignup`).

**Canonical import paths** are defined in each module's `pub use` statements. Consumers should import from the canonical path (e.g., `components::auth::LatestAttemptController`) rather than the internal module path.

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
* `useless_format` — false positive from Dioxus rsx `"\{var}"` interpolation; suppressed via `#![allow(clippy::useless_format)]` in `src/main.rs`

## Testing Policy

Testing is required for behavior changes and bug fixes.

* Add/update tests near changed code when practical; avoid unrelated test churn.
* Prioritize high-risk paths (auth, pairing, sync queue, DHT watchers, peer signaling, migrations).
* Prefer deterministic tests and avoid timing-sensitive flakes.
* For platform-truth behavior (biometrics, deep links, camera, lifecycle), validate on the target platform before release.
* Do not claim “fixed” without verification evidence.

## Performance / Benchmarking Policy

Prevent regressions on hot paths (sync queue, watchers, compression, chat open/send).

* Measure before/after for non-trivial performance changes.
* Prefer representative multi-device/multi-instance scenarios when performance depends on peers.
* Keep core verification commands green:
  * `cargo check --features desktop`
  * `cargo clippy --features desktop -- -D warnings`
  * `~/.cargo/bin/dx build --platform macos`
  * `~/.cargo/bin/dx build --platform web`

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

Platform features: no default (requires `--platform web`, `--platform desktop`, or `--platform mobile`). The `desktop` feature uses Dioxus desktop (webview-based rendering). The `mobile` feature uses Dioxus mobile (webview-based rendering for iOS/Android). Each feature gates the Dioxus renderer and Veilid backend (`default-wasm` vs `default-tokio`).

This project is client-side only. Do not introduce SSR/fullstack/server-function patterns unless explicitly requested.

# Dioxus Practices

Follow current Dioxus patterns used in docs and repo examples:

* Prefer `use_signal`, `use_memo`, `use_effect`, and `use_resource` for state and async data.
* Keep `#[component]` functions simple and use `?` in component bodies when falling through to an `ErrorBoundary`.
* Use `asset!` and `document::Stylesheet` for styles and static assets.
* For async data in this client-only app, prefer `use_resource` and browser/client APIs.

---

# Form Input Patterns

Use the shared form module (`components::shared::form`) for validated text inputs. All form inputs MUST follow this pattern unless the field has complex rendering requirements (join layouts, inline buttons) that don't fit the render functions.

### Hook-first pattern

```rust
use components::shared::{use_form_field_manual, render_validated_password};

let handle = use_form_field_manual("", |v| {
    if validate(v) { None } else { Some("error hint") }
});
```

`FormFieldHandle` provides: `value: Signal<String>`, `error: Memo<Option<&'static str>>`, `is_valid: Memo<bool>`, `is_dirty: Signal<bool>`. Derives `Copy` — pass by value, no cloning needed.

Access via `(handle.value)()`, `(handle.is_valid)()`, `(handle.error)()`. Setters: `handle.value.set(...)`, `handle.is_dirty.set(...)`.

### Render functions

- `render_validated_pin(handle, label, hint, minlength)` — numeric PIN input with an accessible name from `label`, a visible placeholder derived from `label`, and inline hint text that stays hidden until an error exists
- `render_validated_password(handle, label, hint, placeholder, autocomplete)` — password input with an accessible name from `label`, a visible prompt from `placeholder.unwrap_or(label)`, and inline hint text that stays hidden until an error exists
- `render_validated_date(handle, label, hint)` — date picker input that keeps its instructional hint row visible when there is no validation error

Password/PIN wrappers render a plain `input.input-sm.validator.w-full` plus an optional `p.validator-hint`. The date wrapper still uses the structured label shell because its existing profile flow still depends on the always-visible instructional copy.

### FormFeedback

Use `FormFeedback` component for form-level feedback (success/error):

```rust
FormFeedback { kind: FeedbackKind::Success, message: "Saved".into() }
```

For dense surfaces that should avoid the full DaisyUI alert banner, pass `compact: true` to render a small inline text row without the icon:

```rust
FormFeedback { kind: FeedbackKind::Success, message: "Saved".into(), compact: true }
```

### Validation rule

Validators return `Option<&'static str>` where `None` = valid and `Some("hint")` = the inline error text shown in `validator-hint`. Password/PIN wrappers suppress the row until a real error exists; the date wrapper keeps the idle instructional hint.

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
* Root `tailwind.css` is the Tailwind v4 source; the app loads the compiled stylesheet from `assets/tailwind.css`.
* Keep page-level sizing aligned with the `CenteredPage` convention documented in [docs/ui-conventions.md](docs/ui-conventions.md#page-text-sizing-convention).

---

# DHT Sync & Device Pairing

Keep these operational invariants in mind:

* Durable data is **always local-first**: save local → enqueue `PendingOperation` → background drain loop → DHT.
* The queue uses **lane-based parallel execution** for all local users, prioritizing the active user first. Per-lane ordering preserved, cross-lane concurrent. Retries back off and dead-letter (store-first) after max attempts.
* Squashable queue ops keep a **fresh `id` + `sequence_number` on every enqueue**; dedup atomically points at the newest owner, the drain loop re-checks currentness before dispatch, stale DLQ retries never overwrite a newer pending owner, and failed stale-row cleanup is tombstoned durably so restart cannot silently resurrect discarded residue.
* `PendingOperation` supports dynamic `OpType::Model(model_id)` IDs. Runtime interning intentionally leaks for stable `&'static str` identity; assume bounded model-ID cardinality. Soft guardrail: one-time warning at 256 distinct dynamic IDs + debug-build `debug_assert!`.
* Pairing flow: existing device explicitly generates QR/PIN, new device submits PIN+password, superseded pairing tasks clear any staged local commit before remember-me/store-user/hydration side effects can apply, the winning admission path awaits those staged effects inline before returning, same-identity re-pairing reuses the existing local account ID before hydrating identity + conversations from DHT, hydration shares one bounded DHT-read budget across member-head/archive pulls, and canonical share URLs now use `https://oo-app.pages.dev/p/{payload}` / `https://oo-app.pages.dev/c/{username}/{dht_key}`.
* Peer signaling (`app_message`) is fast and ephemeral; DHT remains the durability path for offline peers.
* Conversation state is SMPL-record based with per-member feed subkeys and owner subkeys for manifest/roster/key-ring. When a member's head page overflows, `sync_conv_feed` triggers archive rotation into per-member DFLT(16) child records that chain when full; first-overflow allocation creates the archive DFLT as part of the rotation write, rollover retries reuse a published `next_archive_key`, and `ConvArchiveSync` is the queue `OpType` for archive writes. Invite delivery uses a sender-proved `ConversationInvite` / `ConversationInviteAck` loop so `ConvInviteSignal` keeps retrying until durable receipt. Invite acceptance and cold-open entry hydrate current head pages first, then backfill archive history in a session-scoped task; full hydration still follows archive chains to reconstruct history and now surfaces corrupt archive indexes explicitly.

For details, read:

* [docs/sync-pipeline.md](docs/sync-pipeline.md)
* [docs/dht-architecture.md](docs/dht-architecture.md)
* [docs/watch-system.md](docs/watch-system.md)
* [docs/peer-signaling.md](docs/peer-signaling.md)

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
* **DHT API layer** (`sync_manager`, `store`, `store_trait`, `dict_sync`): All Veilid DHT methods (`with_record`, `with_record_timeout`, `reconcile_write`, `read_from`, `write_to`, `create_record_with_keypair`, `publish_to_dht`) take `&RecordKey` and `Option<&KeyPair>` (or `&KeyPair`) — never owned `RecordKey` or `KeyPair`.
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

## Think in Code — MANDATORY

Analyze/count/filter/compare/search/parse/transform data: **write code** via `context-mode_ctx_execute(language, code)`, `console.log()` only the answer. Do NOT read raw data into context. PROGRAM the analysis, not COMPUTE it. Pure JavaScript — Node.js built-ins only (`fs`, `path`, `child_process`). `try/catch`, handle `null`/`undefined`. One script replaces ten tool calls.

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
- `context-mode_ctx_execute(language: "javascript", code: "...")` — run in sandbox, only stdout enters context

### File reading (for analysis)
If you are reading a file to **edit** it → reading is correct (edit needs content in context).
If you are reading to **analyze, explore, or summarize** → use `context-mode_ctx_execute_file(path, language, code)` instead. Only your printed summary enters context.

### grep / search (large results)
Search results can flood context. Use `context-mode_ctx_execute(language: "javascript", code: "...")` to run searches in sandbox. Only your printed summary enters context.

## Tool selection hierarchy

0. **MEMORY**: `context-mode_ctx_search(sort: "timeline")` — after resume, check prior context before asking user.
1. **GATHER**: `context-mode_ctx_batch_execute(commands, queries)` — Primary tool. Runs all commands, auto-indexes, returns search. ONE call replaces 30+ individual calls.
2. **FOLLOW-UP**: `context-mode_ctx_search(queries: ["q1", "q2", ...])` — Query indexed content. Pass ALL questions as array in ONE call.
3. **PROCESSING**: `context-mode_ctx_execute(language, code)` | `context-mode_ctx_execute_file(path, language, code)` — Sandbox execution. Only stdout enters context.
4. **WEB**: `context-mode_ctx_fetch_and_index(url, source)` then `context-mode_ctx_search(queries)` — Fetch, chunk, index, query. Raw HTML never enters context.
5. **INDEX**: `context-mode_ctx_index(content, source)` — Store content in FTS5 knowledge base for later search.

## Parallel I/O batches

For multi-URL fetches or multi-API calls, **always** include `concurrency: N` (1-8):
- `context-mode_ctx_batch_execute(commands: [3+ network commands], concurrency: 5)` — gh, curl, dig, docker inspect, multi-region queries
- `context-mode_ctx_fetch_and_index(requests: [{url, source}, ...], concurrency: 5)` — multi-URL batch fetch

**Use concurrency 4-8** for I/O-bound work (network calls, API queries). **Keep concurrency 1** for CPU-bound (build, lint) or commands sharing state (ports, lock files, same-repo writes). GitHub API rate-limit: cap at 4 for `gh` calls.

## Output constraints

- Keep responses under 500 words.
- Write artifacts (code, configs, PRDs) to FILES — never return them as inline text. Return only: file path + 1-line description.
- When indexing content, use descriptive source labels so others can `search(source: "label")` later.

## Session Continuity

Skills, roles, and decisions persist for the entire session. Do not abandon them as the conversation grows.

On resume, search BEFORE asking the user — session history is persistent and searchable:

| Need | Command |
|------|---------|
| What did we decide? | `context-mode_ctx_search(queries: ["decision"], source: "decision", sort: "timeline")` |
| What constraints exist? | `context-mode_ctx_search(queries: ["constraint"], source: "constraint")` |

DO NOT ask "what were we working on?" — SEARCH FIRST. If search returns 0 results, proceed as a fresh session.

After /clear or /compact: knowledge base and session stats preserved. Use `ctx purge` to start fresh.

## ctx commands

| Command | Action |
|---------|--------|
| `ctx stats` | Call the `stats` MCP tool and display the full output verbatim |
| `ctx doctor` | Call the `doctor` MCP tool, run the returned shell command, display as checklist |
| `ctx upgrade` | Call the `upgrade` MCP tool, run the returned shell command, display as checklist |
| `ctx purge` | Call the `purge` MCP tool with confirm: true. Wipes knowledge base permanently. |

## graphify

This project has a knowledge graph at graphify-out/ with god nodes, community structure, and cross-file relationships.

When the user types `/graphify`, invoke the `skill` tool with `skill: "graphify"` before doing anything else.

Rules:
- For codebase questions, first run `graphify query "<question>"` when graphify-out/graph.json exists. Use `graphify path "<A>" "<B>"` for relationships and `graphify explain "<concept>"` for focused concepts. These return a scoped subgraph, usually much smaller than GRAPH_REPORT.md or raw grep output.
- Dirty graphify-out/ files are expected after hooks or incremental updates; dirty graph files are not a reason to skip graphify. Only skip graphify if the task is about stale or incorrect graph output, or the user explicitly says not to use it.
- If graphify-out/wiki/index.md exists, use it for broad navigation instead of raw source browsing.
- Read graphify-out/GRAPH_REPORT.md only for broad architecture review or when query/path/explain do not surface enough context.
- After modifying code, run `graphify update .` to keep the graph current (AST-only, no API cost).
