# oo

Local-first, decentralized, peer-to-peer, reactive AI platform built with Rust + Dioxus.

**Platforms:** macOS / Linux / Windows · Web (WASM) · iOS / Android  
**Rust:** nightly (edition 2024)  
**Default feature:** none

---

## Features

- Account auth with username/password + PIN + biometrics
- Device pairing via QR/PIN/password with staged post-admission commit
- End-to-end encrypted SMPL-record chat with durable invites and sender-proof signaling
- TOTP authenticator setup (QR or manual)
- Local snapshots + retention + backup history UI
- Activity bar/modal for queue, DLQ, training, recompression, and background errors
- Shared QR scan/upload/share primitives across pairing, contacts, and TOTP
- Placeholder feature routes: AI, Calendar, Calls

---

## Quick Start

### Prerequisites

- [Rust nightly](https://rustup.rs)
- [dotenvx](https://dotenvx.com)
- [LLVM](https://llvm.org) for web builds (`zstd-sys` C -> WASM)
- Dioxus CLI

```bash
brew install dotenvx/brew/dotenvx
brew install llvm
cargo install --git https://github.com/DioxusLabs/dioxus dioxus-cli
cp .env.example .env
```

### Development

```bash
# Desktop
dotenvx run -- ~/.cargo/bin/dx serve --platform macos --hot-patch false
dotenvx run -- ~/.cargo/bin/dx serve --platform windows --target x86_64-pc-windows-msvc --hot-patch false
dotenvx run -- ~/.cargo/bin/dx serve --platform linux --target x86_64-unknown-linux-gnu --hot-patch false
dotenvx run -- ~/.cargo/bin/dx serve --platform linux --target aarch64-unknown-linux-gnu --hot-patch false

# Web
dotenvx run -- ~/.cargo/bin/dx serve --platform web --hot-patch false

# Mobile build
dotenvx run -- ~/.cargo/bin/dx build --platform ios
dotenvx run -- ~/.cargo/bin/dx build --platform ios --target aarch64-apple-ios-sim
dotenvx run -- ~/.cargo/bin/dx build --platform android
```

### Release Baselines

```bash
# macOS (Apple Silicon)
RUSTFLAGS="-C target-cpu=apple-m1" dotenvx run -- ~/.cargo/bin/dx build --release --platform macos

# iOS/iPadOS
RUSTFLAGS="-C target-cpu=apple-a9" dotenvx run -- ~/.cargo/bin/dx build --release --platform ios

# Android (generic aarch64)
dotenvx run -- ~/.cargo/bin/dx build --release --platform android

# Linux/Windows (x86-64-v3)
RUSTFLAGS="-C target-cpu=x86-64-v3" dotenvx run -- ~/.cargo/bin/dx build --release --platform linux
```

### Build Verification

```bash
# Desktop
cargo check --features desktop
cargo clippy --features desktop -- -D warnings
~/.cargo/bin/dx build --platform macos

# Web
cargo check --features web
cargo clippy --features web -- -D warnings
~/.cargo/bin/dx build --platform web
```

If `assets/tailwind.css` is missing:

```bash
npx @tailwindcss/cli@4 -i tailwind.css -o assets/tailwind.css
```

---

## Architecture

### Technology Stack

| Layer | Tooling | Notes |
|---|---|---|
| UI | Dioxus (git) + Router | Cross-platform reactive UI |
| Styling | Tailwind v4 + DaisyUI + iconify plugin | `bumblebee` + dark theme |
| Network + DHT | Veilid | P2P, DHT, app messaging |
| Serialization | recapn (Cap'n Proto) + automerge | Dual-format local storage |
| Conflict resolution | automerge + autosurgeon | CRDT merge via `doc.merge()` |
| Crypto | Veilid AEAD + Argon2 | E2E encrypted persisted data |
| Compression | zstd level 22 + dictionary | Structured + plain domains |

### Data Directories

Base app id: `com.oo` (`config::app::APP_ID`).

| Platform | Base directory |
|---|---|
| macOS | `~/Library/Application Support/com.oo/.veilid/` |
| Windows | `%APPDATA%\com.oo\.veilid\` |
| Linux | `$XDG_DATA_HOME/com.oo/.veilid/` (default `~/.local/share/com.oo/.veilid/`) |
| iOS | `$CFFIXED_USER_HOME/Library/Application Support/com.oo/.veilid/` |
| Android | `<app files dir>/.veilid/` |
| Web | `.veilid` browser-local storage |

See `src/veilid/config.rs` and `src/config.rs`.

### Data Pipeline

```text
mutate model
  -> serialize (capnp + automerge)
  -> local TableDB save
  -> enqueue PendingOperation
  -> background drain loop
  -> DHT reconcile/write
  -> success cleanup or retry/DLQ
```

---

## User Flows

### Route Gates

1. `AuthRoute` (unauthenticated): login / signup / pairing
2. `OnboardingRoute` (needs setup): terms / DOB / PIN / biometrics (native targets auto-prompt once after a valid PIN unlocks the biometrics step)
3. `Route` (authenticated): AI · TOTP · Chat · Calendar · Calls · Account

### Signup

```text
password -> Argon2(+pepper) -> keypair -> local save
-> enqueue identity create -> onboarding
-> native biometric prompt (if available after valid PIN) -> main app
```

### Login

```text
credential check -> decrypt keypair -> stage remember-me
-> biometric (if enabled) -> PIN fallback gate
-> complete admission -> apply staged effects -> hydrate/sync
```

### Pairing and Contact Input

- Pairing accepts: `oo://pair?data=...`, `https://oo-app.pages.dev/p/{payload}`, or raw payload.
- Contact add accepts: `oo:username#dht_key`, `https://oo-app.pages.dev/c/{username}/{dht_key}`, encoded deep link, or `username|dht_key`.
- Pairing and share actions are explicit-submit; superseded async attempts are discarded.

---

## DHT Record Structure

### Identity Record — DFLT(16)

Each subkey is independently encrypted/compressed unless noted.

| Subkey | Content | Format |
|---|---|---|
| 0 | Profile | Automerge |
| 1 | Security | Automerge |
| 2 | App state | Automerge |
| 3 | Encrypted keypair | Encrypt + plain zstd |
| 4 | Feature registry (`feature_id -> child record key`) | Automerge |
| 5 | Dictionary metadata (`dict_version`) | Automerge |
| 6 | Current dictionary blob | Encrypt-only |
| 7 | Retained dictionary bundle | Encrypt-only |
| 8 | Per-device route blobs for `app_message` | Unencrypted route entries |
| 9–15 | Reserved | — |

Subkey 4 is the growth registry. Child features resolve via `user::record::resolve_child_key_for_id()`.

### Conversation Records — SMPL

One `DHTSchema::smpl(3, members)` record per conversation (1:1 is a 2-member group).

| Subkey range | Writer | Contents |
|---|---|---|
| 0–2 (owner) | Creator identity keypair | Manifest, Roster, KeyRing |
| `3 + (i*2)` | Member _i_ | Feed metadata |
| `3 + (i*2) + 1` | Member _i_ | Head `MessagePage` |

#### Archive Records (per-member DFLT chains)

When head pages exceed threshold, `sync_conv_feed` rotates pages into per-member archive DFLT chains.
- `ArchiveIndex` in subkey 0 tracks `SeqRange` pages and next pointer
- First-overflow allocation is staged and only published after frozen-page + index durability
- Open/accept hydration is head-first; archive history backfills in background

---

## Security Model

| Mechanism | Detail |
|---|---|
| Password hashing | Argon2 + app pepper (`OO_APP_PEPPER`) |
| Storage encryption | AEAD on DHT/local persisted payloads |
| Identity key material | Keypair blob on identity subkey 3 |
| Password rotation | Re-encrypt identity-sensitive subkeys |
| PIN | Argon2 hash (local + synced security state) |
| Biometrics | Platform-native auth bridges |
| Pairing | QR payload + PIN + password; remember-me wrap key remains device-local |
| Deep links | `oo://` + universal links under `https://oo-app.pages.dev` |

---

## Sync Pipeline

```text
local-first write
  -> durable pending op
  -> lane-based parallel drain loop
  -> pre-dispatch currentness/tombstone gating
  -> handler dispatch by OpType / Model ID
  -> success cleanup OR retry/backoff OR DLQ
```

Key invariants:
- Processes all local users (active user prioritized)
- Per-lane ordering, cross-lane concurrency
- Squashable dedup keeps latest owner semantics
- Deleted-account tombstones block stale replay
- Watchers + dispatcher coalesce dirty keys with bounded workers

---

## Compression

Two zstd domains (level 22):

| Domain | Usage |
|---|---|
| Structured | App data (profile/security/state/chat/etc.) with dictionary version header |
| Plain | Keypair blob/raw payloads without dict header |

Dictionary policy:
- Current dict in subkey 6, retained bundle window in subkey 7
- Atomic `(dict_version, dict_bytes)` snapshots per structured write
- Hot in-memory dictionary window + lazy-load older persisted versions
- Trainer runs periodically (min 1h) and skips empty/unchanged corpora
- Recompression rewrites old-version structured rows under row locks

Dual-format local policy:
- Snapshot column is authoritative
- Automerge column kept for merge/sync workflows
- NUL-prefixed currentness marker avoids unnecessary column-1 rebuilds

---

## Global Signals

All are Dioxus `GlobalSignal`s and must be accessed from Dioxus runtime tasks (`spawn`, not `tokio::spawn`).

| Signal | Type | Purpose |
|---|---|---|
| `USER` | `Option<User>` | Active user snapshot |
| `NAV_BAR_ITEMS` | `Vec<NavItemData>` | Dock order |
| `LAST_ACTIVE_ROUTE` | `String` | Route restore |
| `THEME` | `String` | Theme preference |
| `NETWORK_STATUS` | `NetworkStatus` | Veilid attachment/network state |
| `CONVERSATION_META` | `HashMap<Arc<str>, ConversationMetaSnapshot>` | Typing/read/new-data metadata |
| `CONVERSATION_LIST_VERSION` | `u64` | Chat-list invalidation token |
| `SYNC_STATUS` | `SyncPhase` | Queue phase + counts |
| `TRAINING_STATUS` | `TrainingState` | Dictionary trainer lifecycle |
| `UPGRADE_STATUS` | `UpgradeState` | Recompression progress |
| `HYDRATION_STATUS` | `HydrationState` | Post-pairing hydration progress |
| `BACKGROUND_ERRORS` | `Vec<BackgroundError>` | Activity-visible non-fatal background errors |
| `SHOW_ACTIVITY_MODAL` | `bool` | Activity modal visibility |

`SESSION` (`SessionPhase`) is the auth state machine, declared in `src/session/phase.rs`. `RetentionPolicy` is persisted in app state, not a standalone global signal.

## Error Surfacing Policy (E1)

| Class | UI surface | Handling |
|---|---|---|
| Expected user-input errors | Inline near control | Local signal error state, user-safe copy |
| Unexpected foreground failures | `ErrorBoundary` | Propagate with `?` / `throw_error` |
| Background non-fatal failures | Activity UI (`BACKGROUND_ERRORS`) | `report_nonfatal` / `spawn_report` |
| Fire-and-forget cleanup | Usually no UI | `warn!` when useful; `let _ =` only for true cleanup |

### Error Type Policy (E2)

- Use `thiserror` enums when callers branch on error kind.
- Use `anyhow` at orchestration boundaries where errors only propagate with context.
- Never do error-string matching for control flow.

### Global State Governance

- App/session UI globals live in `src/main.rs`.
- Operational status globals live in `src/storage/*` with update helpers.
- Domain-local statics/caches live in owning domain modules.
- Add globals in narrowest owner and update docs (`README.md` + `AGENTS.md`) in same change.

### Global State Index

| State | Owner | Notes |
|---|---|---|
| `USER`, `NAV_BAR_ITEMS`, `LAST_ACTIVE_ROUTE`, `THEME`, `NETWORK_STATUS`, `CONVERSATION_META` | `src/main.rs` | Core app signals |
| `SESSION` | `src/session/phase.rs` | Auth state machine |
| `CONVERSATION_LIST_VERSION` | `src/chat/models/conversation.rs` | Chat list invalidation token |
| `SHOW_ACTIVITY_MODAL` | `src/components/overlays/mod.rs` | Overlay-local UI signal |
| `SYNC_STATUS`, `TRAINING_STATUS`, `UPGRADE_STATUS`, `HYDRATION_STATUS`, `BACKGROUND_ERRORS` | `src/storage/*` | Operational state signals |
| `CONV_MANAGER` | `src/main.rs` | Process-local watch lifecycle manager (not a GlobalSignal) |
| `LOCAL_ROUTE`, `ROUTE_CACHE` | `src/chat/signal/*` | Route publish/cache state |
| `SYNC_QUEUE`, `IS_PROCESSING`, `DELETED_ACCOUNT_TOMBSTONES` | `src/sync/queue*.rs` | Queue runtime + stale dispatch gate |
| Pending-op indexes + sequence (`indexes()/INSTANCE`, `SEQ_COUNTER`) | `src/sync/pending_ops/mod.rs` | Durable dedup + monotonic sequence |
| Veilid API/update/dispatcher statics | `src/veilid/core/*`, `src/veilid/change_dispatcher.rs` | API handle + dirty-key dispatch state |
| Compression registry/pools/counters | `src/compression/*` | Dict/window/pool + recompression metrics |
| Session epoch + crypto cache | `src/session/epoch.rs`, `src/user/session_crypto.rs` | Session invalidation + per-user crypto cache |
| `DEVICE_WRAP_KEY` | `src/user/store_device_wrap.rs` | Process-local remember-me wrap-key cache |

---

## Project Structure

```text
src/
  app/                 # shell/startup/router orchestration
  router/              # route enums + nav layout + dock reorder
  components/          # auth/features/settings/shared(form/)/overlays UI
  chat/                # models, record sync/hydration, watcher, signaling, storage
  user/                # auth, onboarding, pairing, identity record, sync, store, crypto
  session/             # session epoch + phase state machine
  sync/                # queue runtime, pending-op persistence, handler registry
  storage/             # CrdtModel infrastructure, snapshots, status signals, migrations
  compression/         # dictionary codec/trainer/recompression/training queue
  veilid/              # API lifecycle, DHT/table store, update ingress, dispatcher
  platform/            # deep links, share, QR rendering/scanning, theme/device ID
  helpers/             # crypto primitives, validation, async/time/network, locks
  models/              # app_state, pending_operation, totp models
  schemas/             # capnp schema definitions
native/
  android/veilid-init-bridge/  # JNI bridge for Veilid Android globals
  runtime-nudge-bridge/        # Android/Apple runtime nudge bridge
landing/
  Astro site for universal links (`/p/*`, `/c/*`) and app download/redirect UX
```

### Boundary Guardrails

- Keep domain logic in domain modules; avoid catch-all helpers.
- `helpers/` is only for true cross-domain utilities.
- User-domain boundaries:
  - auth/session transitions: `src/user/auth.rs`
  - crypto/biometric/pairing transforms: `src/user/crypto*.rs`, `src/user/pairing_crypto.rs`
  - persistence/cleanup/wrap key: `src/user/store*.rs`
  - identity record + sync: `src/user/record*.rs`, `src/user/sync_*.rs`
- Prefer facade + focused submodules only where boundaries are hard.
- **Form inputs**: Use `use_form_field_manual` from `components::shared::form` for validated form inputs. See `AGENTS.md § Form Input Patterns`.

---

## App Pepper (`OO_APP_PEPPER`)

Auth key derivation uses an app-level pepper compiled via `option_env!("OO_APP_PEPPER")`.

```bash
# .env must contain OO_APP_PEPPER=<secret>
dotenvx run -- cargo build --release
```

Never commit the pepper.

---

## Deep-Dive Documentation

- [docs/dht-architecture.md](docs/dht-architecture.md)
- [docs/sync-pipeline.md](docs/sync-pipeline.md)
- [docs/watch-system.md](docs/watch-system.md)
- [docs/peer-signaling.md](docs/peer-signaling.md)
- [docs/concurrency.md](docs/concurrency.md)
- [docs/compression.md](docs/compression.md)
- [docs/ui-conventions.md](docs/ui-conventions.md)

## Contributing

See [AGENTS.md](AGENTS.md) for coding policy, architecture constraints, and workflow standards.

### Knowledge Graph

This project uses [graphify](https://github.com/safishamsi/graphify) for codebase navigation. The knowledge graph lives in `graphify-out/` and should be consulted before grep/glob for architecture questions. After code changes, run `graphify update .` to keep it current. Repo-specific graph exclusions live in `.graphifyignore` so generated build outputs do not pollute the graph.
