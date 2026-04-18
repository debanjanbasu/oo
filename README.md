# oo

A local-first, decentralized, peer-to-peer, distributed, agentic, reactive AI platform.

**Author:** Debanjan Basu
**Platforms:** Desktop (macOS / Linux / Windows) · Web (WASM) · Mobile (iOS / Android)
**Rust:** Latest nightly (edition 2024) · **Default feature:** `mobile`

---

## Features

- **Authentication** — Username/password signup, remember-me, multi-factor (PIN + biometrics)
- **TOTP Authenticator** — Add and manage 2FA tokens via QR scan or manual entry
- **P2P Chat** — End-to-end encrypted group-capable conversations (1:1 is a 2-member group) using a single SMPL DHT record per conversation (owner subkeys + per-member subkeys), sender-signed peer signaling (typing, read receipts, message nudges, and proof-verified invites/acks via Veilid `app_message`) with DHT-watch fallback, incremental watcher refresh of manifest/roster/key-ring/feed metadata, durable account-scoped pending invites that survive restart/logout, ack-backed invite delivery retries until durable receipt, and head-first open/accept hydration that renders current head pages first while archive history backfills in a session-scoped background task with inline loading/error state. Contact management still uses QR/manual exchange where **Copy** stays compact (`oo:username#dht_key`) while **Share** emits a richer QR + multiline bundle with canonical universal-link landing URLs (`https://oo-app.pages.dev/c/{username}/{dht_key}`); legacy fragment links remain readable during the rollout window
- **Device Pairing** — Generate a QR code explicitly on the signed-in device, then scan/paste it and submit a 6-digit PIN + account password on the new device to sync identity across devices. Superseded pairing/share attempt tasks are cancelled when inputs change, same-identity re-pairing reuses the existing local account ID, and the paired-device local commit (store-user, remember-me, hydration kickoff) is staged until that exact admission attempt fully authenticates and its awaited admission path applies those effects inline. Eager conversation hydration (`hydrate_all_conversations` pulls all key rings, manifests, rosters, and message history from DHT) only begins after that winning post-admission commit applies, and the run now shares one bounded DHT-read budget across all member-head and archive pulls instead of stacking nested fan-out per conversation. **Copy** still uses `oo://pair?data=...`; **Share** emits QR image + multiline pairing details with canonical universal-link landing URLs (`https://oo-app.pages.dev/p/{payload}`), while legacy fragment links remain readable during rollout
- **Settings** — Profile (date of birth), Security (PIN, password, biometrics), Account (delete)
- **Data & Backups** — Local snapshots with auto-compaction (16 KB threshold), configurable retention policy (30/90 days or forever), and backup-history UI
- **Activity & Recovery** — Activity bar + modal for network quality, queue depth, dead-letter retry/dismiss actions, dictionary training, and recompression progress
- **QR Workflows** — Shared QR scan/upload/share components used across pairing, contacts, and TOTP setup
- **AI** — Placeholder (coming soon)
- **Calendar** — Placeholder (coming soon)
- **Calls** — Placeholder (coming soon)

---

## Quick Start

### Prerequisites

- [Rust](https://rustup.rs) (latest nightly toolchain)
- [dotenvx](https://dotenvx.com) for secure build-time pepper injection
- [LLVM](https://llvm.org) (web target only) — Apple clang cannot compile C to `wasm32-unknown-unknown`; Homebrew LLVM provides a clang that can

```bash
brew install dotenvx/brew/dotenvx
brew install llvm                   # required for web builds (zstd-sys C → WASM)
cargo install --git https://github.com/DioxusLabs/dioxus dioxus-cli
```

Create the `.env` file from the example:

```bash
cp .env.example .env
```

### Development

Desktop (run on the host OS):

```bash
dotenvx run -- ~/.cargo/bin/dx serve --platform macos                           # Apple Silicon (M1+)
dotenvx run -- ~/.cargo/bin/dx serve --platform windows --target x86_64-pc-windows-msvc   # x86-64-v3 (Haswell+)
dotenvx run -- ~/.cargo/bin/dx serve --platform linux --target x86_64-unknown-linux-gnu    # x86-64-v3 (Haswell+)
dotenvx run -- ~/.cargo/bin/dx serve --platform linux --target aarch64-unknown-linux-gnu   # ARM64
```

Web (requires LLVM):

```bash
dotenvx run -- ~/.cargo/bin/dx serve --platform web
```

### Mobile

```bash
# iOS device
dotenvx run -- ~/.cargo/bin/dx build --platform ios

# iOS simulator
dotenvx run -- ~/.cargo/bin/dx build --platform ios --target aarch64-apple-ios-sim

# Android
dotenvx run -- ~/.cargo/bin/dx build --platform android
```

### Release / Distribution

Dev builds use `target-cpu=native` for maximum performance on the build machine. For distribution, pin the CPU baseline in CI to ensure compatibility:

```bash
# macOS — M1 baseline (all Apple Silicon Macs)
RUSTFLAGS="-C target-cpu=apple-m1" dotenvx run -- ~/.cargo/bin/dx build --release --platform macos

# iOS/iPadOS — A9 baseline (iPhone 6s+/iPad 5th gen+, oldest devices running iOS 16)
RUSTFLAGS="-C target-cpu=apple-a9" dotenvx run -- ~/.cargo/bin/dx build --release --platform ios

# Android — generic aarch64 baseline (covers all 64-bit Android devices)
dotenvx run -- ~/.cargo/bin/dx build --release --platform android

# Linux / Windows — Haswell+ baseline (x86-64-v3)
RUSTFLAGS="-C target-cpu=x86-64-v3" dotenvx run -- ~/.cargo/bin/dx build --release --platform linux
```

### Build Verification

```bash
cargo check                        # quick compilation check
cargo clippy -- -D warnings        # strict lint (nursery + pedantic = deny)
```

Manual CSS generation (when `assets/tailwind.css` is missing):

```bash
npx @tailwindcss/cli@4 -i tailwind.css -o assets/tailwind.css
```

---

## Architecture

### Technology Stack

| Layer | Crate / Tool | Role |
|-------|-------------|------|
| UI | Dioxus (git) | Cross-platform reactive framework with router |
| Styling | Tailwind CSS v4 + DaisyUI + `@iconify/tailwind4` | Design system (`bumblebee` light + `bumblebee-dark` OLED dark theme) |
| Network | Veilid | Decentralized P2P networking and DHT storage |
| Serialization | recapn (Cap'n Proto) + automerge | Dual-format storage (Cap'n Proto col 0 + automerge col 1) for CrdtModel tables and LocalConversation |
| Conflict resolution | automerge + autosurgeon | CRDT-based cross-device sync via native `doc.merge()` |
| Encryption | Veilid crypto (AEAD + Argon2) | End-to-end encrypted storage |
| Compression | zstd (level 22) | Single trained dictionary (Structured + Plain) |

### Data Directories

Veilid stores its on-disk state (protected store, block store, table store) under a platform-specific base directory. The app identifier is `com.oo` (defined in `config::app::APP_ID`).

| Platform | Base directory |
|----------|---------------|
| macOS | `~/Library/Application Support/com.oo/.veilid/` |
| Windows | `%APPDATA%\com.oo\.veilid\` |
| Linux | `$XDG_DATA_HOME/com.oo/.veilid/` (default: `~/.local/share/com.oo/.veilid/`) |
| iOS / Android | `$HOME/Documents/.veilid/` |
| Web (WASM) | `.veilid` (browser-local, Veilid WASM storage) |

See `src/veilid/config.rs` for the resolution logic and `src/config.rs` (`app` module) for the shared constants.

### Data Pipeline

Every mutation follows one path:

```
 ┌──────────────┐    ┌──────────────────┐    ┌─────────────────┐    ┌───────────┐
 │  Serialize    │───▶│  Save to local   │───▶│  Enqueue         │───▶│ Background│
 │  (dual-format │    │  (Veilid TableDB)│    │  PendingOperation│    │ DHT sync  │
 │  Cap'n Proto  │    │  col 0: capnp    │    └─────────────────┘    └─────┬─────┘
 │  + automerge) │    │  col 1: automerge│                                │
 └──────────────┘    └──────────────────┘                       ┌──────────▼──────────┐
                                                               │ Success → done       │
                                                               │ Fail (5x) → DLQ     │
                                                               └─────────────────────┘
```

The drain loop in `sync/queue.rs` processes ops for **all local users** and dispatches via the dynamic handler registry (`sync/handler.rs`). Queue-windowing, active-user prioritization, a per-account deleted-account tombstone, and retry scheduling/dead-letter decisions are centralized in `sync/queue_policy.rs` to keep queue orchestration focused. Handlers are registered at startup in `sync/init.rs` (identity/child/conversation/system groups), with system handlers living in `sync/system_ops.rs`. Automerge DHT writes use `reconcile_write` / `reconcile_write_open` helpers in `veilid/store.rs` (load → reconcile → store in one call).

---

## User Flows

Three route enums switch based on authentication state:

### 1. AuthRoute (unauthenticated)

Login / Signup → Device Pairing

### 2. OnboardingRoute (needs setup)

PostRegister → Set PIN → Accept terms → Enter date of birth

### 3. Route (authenticated)

AI (default) · TOTP · Chat · Calendar · Calls · Account settings

- `NavLayout` wraps authenticated routes with a reorderable dock navigation bar and only restores the last active route when auth lands on the default `/ai` entry route, so explicit deep links/bookmarks keep control
- Chat list ↔ conversation transitions use router navigation, so in-app chat moves do not reload the shell
- Account sub-pages (Profile, Security, Snapshots, Pairing) are nested under `/account` via `#[nest]`

### Signup Flow

```
Password → Argon2 hash (+ pepper) → generate keypair → save locally
  → enqueue CreateIdentity → PostRegister onboarding → PIN setup → main app
```

### Login Flow

```
Check credentials → decrypt keypair → stage remember-me for this admission attempt
  → biometric check (if enabled) → PIN gate (if biometric fails/unavailable; failed-attempt cooldown metadata is persisted so remount/restart cannot bypass lockout, and only true max-attempt exhaustion wipes the pending session)
  → full admission (awaited) → apply staged side effects inline → hydrate user + sync
```

### Pairing + Contact Input Normalization

- Pairing intake accepts any of: deep link (`oo://pair?data=...`), canonical landing URL (`https://oo-app.pages.dev/p/{payload}`), legacy fragment landing URL (`https://oo-app.pages.dev/#p/{payload}`), or raw payload.
- Pairing share and pair actions are explicit submit steps; editing any pairing input immediately supersedes older async work before QR/error/admission state is updated, staged paired-device local effects are discarded until the surviving admission attempt reaches `Authenticated`, and the pairing screen is the single owner that consumes pending pair-link payloads after routers only peek at the pending route target.
- Add-contact intake accepts compact identity (`oo:username#dht_key`), canonical landing URL (`https://oo-app.pages.dev/c/{username}/{dht_key}`), legacy fragment landing URL (`https://oo-app.pages.dev/#c/{username}/{dht_key}`), encoded deep link (`oo://chat?data=...`), and raw `username|dht_key`. Undoing a just-added contact now removes the pending contact, clears provisional local conversation state, and cancels queued bootstrap/invite-delivery work tied to that add.

---

## DHT Record Structure

### Identity Record — DFLT(16)

Each user identity is stored as a single DFLT(16) DHT record with independently encrypted subkeys:

| Subkey | Content | Format |
|--------|---------|--------|
| 0 | Profile (username, DOB, terms acceptance) | Automerge CRDT |
| 1 | Security (PIN hash, biometrics flag) | Automerge CRDT |
| 2 | App state (navigation order) | Automerge CRDT |
| 3 | Encrypted keypair blob | Password-encrypted, zstd compressed |
| 4 | Feature Registry (`feature_id → child record key`) | Automerge CRDT map |
| 5 | Dictionary metadata (`dict_version`) | Automerge CRDT |
| 6 | Current trained dictionary blob | Encrypt-only (no dict-compression) |
| 7 | Retained dictionary bundle window | Encrypt-only (no dict-compression) |
| 8 | Per-device route blobs (multi-entry list of private routes for `app_message` delivery) | Unencrypted, per-device timestamped |
| 9–15 | Reserved | — |

Subkey 4 acts as a dynamic registry enabling near-infinite growth beyond the 8 KB record limit. Features resolve child record keys via `user::record::resolve_child_key_for_id()`.

### Conversation Records (SMPL Architecture)

Conversations use a single `DHTSchema::smpl(3, members)` record per conversation. 1:1 chats are 2-member groups with no special case. The owner gets 3 subkeys (o_cnt=3); each member gets 2 subkeys. Messages live in participant-owned subkeys within the SMPL record. Clients merge all active feeds locally by timestamp.

| Subkey range | Writer | Contents |
|--------------|--------|----------|
| **0–2** (owner) | Creator's identity keypair | 0 = `ConversationManifest` (title, kind, owner_identity_key, created_at) · 1 = `ConversationRoster` (members list with role, status per member) · 2 = `ConversationKeyRing` (per-member DH-wrapped conversation key) |
| **3 + (i×2)** | Member _i_'s identity keypair | Feed meta (`ParticipantFeedMeta`: last_seq, last_message_at, archive_key, archive_page_count, head_page_start_seq) |
| **3 + (i×2) + 1** | Member _i_'s identity keypair | Head page (`MessagePage`: messages Vec, page_seq_start/end). Target ~24 KB. Overflows trigger archive rotation. |

#### Archive Records (per-member DFLT chains)

When a member's head page exceeds the size threshold, `sync_conv_feed` triggers archive rotation: the head page is split (`split_for_rotation`), frozen pages are written to a per-member **DFLT(16)** archive record via `write_archive_page`, and a fresh head page continues accumulating. Archive records chain when full (15 data pages per DFLT, subkey 0 = `ArchiveIndex` with `SeqRange` entries and optional pointer to the next DFLT). First-overflow allocation now stages the archive key locally and only publishes `feed_meta.archive_key` after the frozen page + index are durably written, while rollover retries reuse an already-published `next_archive_key` instead of minting another orphan DFLT. Invite acceptance first hydrates manifest/roster/key-ring plus the current head pages for every member before any local `ConvFeedSync` enqueue can write feed defaults back to DHT, then kicks archive backfill to a session-scoped background task so the conversation opens immediately without making accept O(history). Cold-open conversation entry uses the same head-first hydration path: recent head state saves locally and renders first, while older archive history backfills afterward. Full hydration (`hydrate_conversation`) still follows archive chains via `load_archive_chain`, now surfacing corrupt archive indexes as visible background errors instead of silently defaulting them away.

---

## Security Model

| Mechanism | Detail |
|-----------|--------|
| Password hashing | Argon2 with app-level pepper (`OO_APP_PEPPER`, compiled via `option_env!`) |
| Storage encryption | AEAD encryption on every DHT subkey — identity records use password-derived `SharedSecret`; conversation records use a per-conversation symmetric key distributed via DH-wrapped key ring |
| Keypair storage | Separately encrypted blob on subkey 3 |
| Password change | Re-encrypts all AEAD subkeys (0, 1, 2, 4) with new secret |
| PIN | Argon2 hash stored locally and synced to DHT security subkey |
| Biometrics | Platform-native (Touch ID, Face ID, Windows Hello) |
| Device pairing | QR code with base64url-encoded `RecordKey` + 6-digit PIN verification; remember-me hashes stay wrapped by a device-local key, that key is cached for the current app session after first use, and the wrapped blob is never transferred during pairing |
| Deep links | `oo://pair?data=<base64url>` custom-scheme support plus universal/app-link landing URLs under `https://oo-app.pages.dev/p/*` and `https://oo-app.pages.dev/c/*` |

All data at rest and in transit is encrypted. The pepper is injected at build time from `.env` via `dotenvx` and must never be committed.

---

## Sync Pipeline

```
Local mutation
  → serialize (Cap'n Proto packed)
  → compress (zstd level 22, trained dictionary)
  → encrypt (AEAD with SharedSecret)
  → store locally (Veilid TableDB)
  → enqueue PendingOperation (persisted; squashable ops keep fresh ids/sequence numbers while dedup atomically hands ownership to the latest row)
  → background drain loop wakes (OnceLock<Notify> + ProcessingGuard RAII)
  → drain ops for ALL local users (active user prioritized via stable sort)
  → pre-dispatch currentness/version + deleted-account tombstone gate skips replaced or locally deleted rows before handler dispatch
  → build DhtContext per op → dispatch by OpType
  → success: durable completion cleanup/remove
  → failure after 5 retries: move to Dead Letter Queue (persisted, retryable from UI, stale retries never overwrite newer pending owners)
```

`PendingOperation` uses dynamic `OpType::Model(model_id)` values for child-record
sync handlers. Deserialization interns dynamic IDs to `&'static str` for stable
dispatch identity. This pool is expected to remain small and bounded by model
types in use; a soft guardrail logs once at 256 distinct dynamic IDs and triggers
`debug_assert!` in debug builds, while release builds preserve current behavior.

Queue rebuild (`pending_ops::init_indexes`) self-heals legacy duplicate pending / dead-letter
rows by keeping the newest owner per dedup key, pruning stale duplicates, and dropping durable
completion / row-cleanup markers that were written to prevent replay or stale-row resurrection
after partial queue cleanup failures.

Remote updates arrive via DHT `ValueChange` watches (`user/watcher.rs`, `chat/watcher.rs`). Local watch ingress and the secondary change dispatcher both coalesce dirty keys with bounded concurrency; if the secondary dispatcher saturates, it schedules a forced conversation resync sweep instead of dropping events. Conversation watcher pulls now refresh manifest, roster, key ring, feed metadata, and touched head pages incrementally, while archive bodies are backfilled lazily only when feed metadata indicates a gap. Queue-owned `SYNC_STATUS` refresh is coalesced at drain start/end instead of per-op bookkeeping, while manual queue mutations still refresh immediately. Auto-compaction archives snapshots when docs exceed 16 KB, but now revalidates the snapshot bytes, automerge bytes, and currentness marker under the same account lock before replacing column 1 so stale background compaction cannot leave old automerge data marked current. Snapshot maintenance is serialized per `(model, account)`, and retention / hard-cap cleanup only removes index entries after the backing blob delete succeeds.

---

## Compression

Two compression domains, both at zstd level 22:

| Domain | Subkeys | Content |
|--------|---------|---------|
| Structured | 0, 1, 2, 4, TOTP children, feed messages, manifests, rosters | All application data — profile, security, app state, pointers, chat |
| Plain | 3 (keypair blob) | No trained dictionary, raw zstd |

A single trained dictionary serves all structured data. DHT sync now publishes both the current dictionary blob (subkey 6) and a retained recent-version bundle window (subkey 7) so fresh devices can decode older structured payloads before every row has been rewritten. Dictionaries are generated from samples in `src/bin/sample_generator.rs`, versioned for cross-device compatibility, and activated through the same swap path whether they were trained locally or received from another device. At build time, `build.rs` filters blank/whitespace-only/comment-only sample lines before retraining the embedded dictionary; if no usable samples remain or the sample hash is unchanged, it keeps the existing embedded dictionary and prints a cargo warning instead of failing bootstrap. A background trainer (`trainer.rs`) rebuilds dictionaries at minimum 1-hour intervals and also skips if its merged corpus resolves to no usable samples. The recompression manager now recounts remaining old-version rows from local structured tables before each cycle, performs best-effort in-place rewrites under row-level local write locks, and intentionally keeps historical dictionary blobs in local `oo_dicts` storage until end-to-end cleanup is proven safe.

Structured compression now snapshots `(dict_version, dict_bytes)` atomically per write, uses pooled zstd contexts keyed by domain + dictionary version, and still requires a version header plus an exact dictionary-version match at decode time (no structured legacy/frame/plain compatibility fallback). The in-memory registry keeps a hot `MAX_DICT_VERSIONS` window, while older persisted dictionaries are lazy-loaded from `oo_dicts` on demand when older structured payloads are read. Plain compression writes raw zstd frames without a version header, while plain decoders still accept older version-prefixed plain blobs during migration. `CrdtModel` and `LocalConversation` local reads now use snapshot-only fast path and no longer fall back to column-1 automerge bytes when snapshots are missing. Dual-format CRDT tables keep the authoritative snapshot in column 0 and persist a reserved NUL-prefixed column-1 currentness hash derived from those snapshot bytes so `pull_and_merge()` can skip rebuilding column 1 when it already matches the current snapshot.

---

## Global Signals

All signals are `GlobalSignal`s that require the Dioxus runtime (access via `spawn`, not `tokio::spawn`).

| Signal | Type | Purpose |
|--------|------|---------|
| `USER` | `Option<User>` | Current authenticated user |
| `SESSION` | `SessionPhase` | Session state machine (`Anonymous`, `PendingSecondFactor`, `Authenticated`) |
| `NAV_BAR_ITEMS` | `Vec<NavItemData>` | Reorderable navigation dock items |
| `LAST_ACTIVE_ROUTE` | `String` | Route restoration across sessions |
| `THEME` | `String` | UI theme preference (`"system"`, `"light"`, `"dark"`) — persisted in `AppState` and synced via DHT |
| `NETWORK_STATUS` | `NetworkStatus` | Veilid attachment state |
| `CONVERSATION_META` | `HashMap<Arc<str>, ConversationMetaSnapshot>` | DHT watcher + `app_message` updates per conversation: `read_up_to`, `read_at`, `typing_at`, `typers_count`, and `typing_peers` (ephemeral typing state from `app_message`, not persisted to DHT) |
| `CONVERSATION_LIST_VERSION` | `u64` | Chat-list invalidation token in `chat::conversation`; bumped only when `ConversationIndex` entry fields that affect preview/unread/order change |
| `SYNC_STATUS` | `SyncPhase` | Queue phase (`Idle`, `Processing`, `Drained`) with pending + dead-letter counts |
| `TRAINING_STATUS` | `TrainingState` | Dictionary trainer state (`InProgress` or `Idle { last_trained_epoch_ms }`) |
| `UPGRADE_STATUS` | `UpgradeState` | Recompression migration progress (`domain`, `total`, `completed`) |
| `HYDRATION_STATUS` | `HydrationState` | Post-pairing conversation hydration progress (`Idle`, `InProgress { total, completed, failed }`, `TimedOut { completed, total }`); cleared during session cleanup |
| `BACKGROUND_ERRORS` | `Vec<BackgroundError>` | User-visible background non-fatal failures shown in Activity modal |
| `SHOW_ACTIVITY_MODAL` | `bool` | UI-local activity modal visibility state (`components/overlays/mod.rs`) |

`SYNC_STATUS`, `TRAINING_STATUS`, `UPGRADE_STATUS`, `HYDRATION_STATUS`, and `BACKGROUND_ERRORS` are declared in `storage/` and power the `ActivityBar` / `ActivityModal` operational UI.

`RetentionPolicy` (Days30 / Days90 / Forever) is stored inside `SyncAppState` and synced across devices via DHT — not a standalone global signal.

## Error Surfacing Policy (E1)

Use this matrix to keep user feedback consistent and avoid logs-only failures.

| Failure class | Typical examples | Surface to user | Engineering handling |
|---|---|---|---|
| Expected inline errors (predictable user-interaction failures) | Wrong password/PIN, invalid QR payload, malformed input, missing required field | Inline near the active control (`text-error`) | Keep local `use_signal` error state with user-safe copy; do not send to `ErrorBoundary` |
| Unexpected foreground failures | Action handler/storage/decode failures during active UI flows not expected in normal use | Bubble to nearest `ErrorBoundary` (fallback UI) | Use `?` / `throw_error` for unexpected paths; keep technical detail in logs/context |
| Detached/background non-fatal failures | Queue retry issues, watcher merge/store failures, trainer/recompression non-fatal failures | Activity surfaces (`BACKGROUND_ERRORS` via Activity modal/bar) | Route through `storage::background_errors::{report_nonfatal, spawn_report}` |
| Logging-only fire-and-forget | Best-effort cleanup/shutdown/delete cascades where no user action is possible | No dedicated UI surface required | `warn!` if useful; allow `let _ =` only for true cleanup or platform best-effort calls |

### Error Type Policy (E2)

Use typed domain errors where behavior branches, and `anyhow` where errors only need propagation/context.

| Situation | Preferred type | Why |
|---|---|---|
| Domain/feature errors with caller branching (validation, auth outcomes, pairing failures, schema mismatch fallbacks) | `thiserror` enum | Stable variants prevent brittle string matching and make UX mapping explicit |
| Orchestration boundaries (component actions, sync pipelines, app/service entrypoints) | `anyhow::Result<T>` | Fast propagation with context for unexpected failures |
| Crossing from typed domain to orchestration layer | `?` conversion into `anyhow` | Keep local branching typed while preserving ergonomic top-level flow |

Rule of thumb: if a caller must distinguish failure kinds, model it with `thiserror`; if it only needs to fail with context, use `anyhow`.

### Global State Governance

- App-level UI/session globals (`USER`, `SESSION`, `NAV_BAR_ITEMS`, `LAST_ACTIVE_ROUTE`, `THEME`, `NETWORK_STATUS`, `CONVERSATION_META`) live in `src/main.rs`.
- Operational/status globals (`SYNC_STATUS`, `TRAINING_STATUS`, `UPGRADE_STATUS`, `HYDRATION_STATUS`, `BACKGROUND_ERRORS`) live in `src/storage/` beside their updater helpers.
- Feature-local globals or static caches should live in their owning domain module (`src/chat/*`, `src/veilid/*`, `src/compression/*`, `src/user/*`) and stay out of unrelated shared modules (for example, `chat::conversation` owns the chat-list invalidation token).
- When adding a global: prefer the narrowest owner module, define mutation helpers near the declaration, avoid writing from `tokio::spawn`, and document the new global in both `README.md` and `AGENTS.md` in the same change.

### Global State Index

Quick index of high-signal globals/statics for discoverability. This is intentionally curated (not every static), and should be updated when ownership or lifecycle changes.

| State | Owner module | Backing type | Lifecycle / ownership note |
|---|---|---|---|
| `USER`, `SESSION`, `NAV_BAR_ITEMS`, `LAST_ACTIVE_ROUTE`, `THEME`, `NETWORK_STATUS`, `CONVERSATION_META` | `src/main.rs` | `GlobalSignal<...>` | App-level UI/session signals; `SESSION` is the auth state machine, `USER` is a derived convenience signal; `CONVERSATION_META` writes/reset funnel through `chat::conversation` helper APIs on the Dioxus runtime (`spawn`, not `tokio::spawn`) |
| `CONVERSATION_LIST_VERSION` | `src/chat/models/conversation.rs` | `GlobalSignal<u64>` | Domain-owned chat-list invalidation token; bump only via `chat::conversation` helpers when `ConversationIndex` preview/unread/order-visible fields change |
| `SHOW_ACTIVITY_MODAL` | `src/components/overlays/mod.rs` | `GlobalSignal<bool>` | UI-local overlay visibility; intentionally owned by overlays module |
| `SYNC_STATUS` | `src/storage/sync_status.rs` | `GlobalSignal<SyncPhase>` | Queue phase and counts surfaced in Activity UI |
| `TRAINING_STATUS` | `src/storage/training_status.rs` | `GlobalSignal<TrainingState>` | Compression training lifecycle status |
| `UPGRADE_STATUS` | `src/storage/upgrade_status.rs` | `GlobalSignal<UpgradeState>` | Recompression migration progress |
| `HYDRATION_STATUS` | `src/storage/hydration_status.rs` | `GlobalSignal<HydrationState>` | Post-pairing conversation hydration progress with timeout tracking; reset via `clear_hydration_status()` during session cleanup |
| `BACKGROUND_ERRORS` | `src/storage/background_errors.rs` | `GlobalSignal<Vec<BackgroundError>>` | User-visible background non-fatal failures |
| `CONV_MANAGER` | `src/main.rs` | `LazyLock<Mutex<ConversationManager>>` | Process-local watch ownership and lifecycle coordinator |
| `LOCAL_ROUTE`, `ROUTE_CACHE` | `src/chat/signal/` | `OnceLock<RwLock<...>>` | Ephemeral private-route publish/cache state for `app_message` delivery |
| `SYNC_QUEUE`, `IS_PROCESSING`, `DELETED_ACCOUNT_TOMBSTONES` | `src/sync/queue.rs` | `OnceLock<SyncQueue>`, `AtomicBool`, `OnceLock<Mutex<HashSet<String>>>` | Single queue runtime, processing guard, and per-account delete tombstones that block stale dispatch after local wipe |
| `indexes()/INSTANCE`, `SEQ_COUNTER` | `src/sync/pending_ops/mod.rs` | `OnceLock<RwLock<Indexes>>`, `AtomicU64` | In-memory pending/dead-letter dedup + username-cleanup indexes and monotonic enqueue sequencing |
| `VEILID_API`, `UPDATE_INGRESS`, `CHANGE_DISPATCHER`, `ROUTING_CONTEXT`, `ROUTING_CONTEXT_INIT_LOCK` | `src/veilid/core/api.rs`, `src/veilid/core/updates.rs`, `src/veilid/change_dispatcher.rs`, `src/veilid/store.rs` | `Mutex<Option<...>>` / `OnceLock<...>` / `RwLock<Option<...>>` | Veilid API handle, bounded dirty-key routing/coalescing state, overflow-triggered resync state, and read-fast routing-context cache/init gate |
| `TABLE_CACHE`, `TABLE_OPEN_LOCKS` | `src/veilid/table_store.rs` | `OnceCell<...>` | TableDB handle cache, per-table/per-column-count open serialization, and row-level write-lock coordination via `store_lock` |
| `REGISTRY` (handlers), `REGISTRY` (store locks), `MIGRATION_REGISTRY`, `REWRITE_QUEUE` | `src/sync/handler.rs`, `src/helpers/store_lock.rs`, `src/storage/migration.rs` | `OnceLock` / `LazyLock` | Runtime registries for sync dispatch, per-key lock ownership, and migration rewrite pipeline |
| `REGISTRY`, `CODEC_POOLS`, `COLLECTOR`, `PENDING_COUNT`, `OLD_VERSION_COUNT` | `src/compression/codec.rs`, `src/compression/samples.rs`, `src/compression/recompression.rs` | `OnceLock`, `Mutex`, `AtomicUsize`, `AtomicU64` | Compression dictionary state, pooled zstd contexts, sample collector queue pressure, and exact remaining-old-row recompression metrics |
| `APP_PEPPER`, `CRYPTO_API`, `CRYPTO` | `src/helpers/crypto/encryption.rs` | `OnceLock` / `OnceCell` | Crypto singleton/cache state for pepper material and Veilid crypto guards |
| `SESSION_EPOCH`, `SESSION_TX`, `SESSION_CRYPTO` | `src/session/epoch.rs`, `src/user/session_crypto.rs` | `AtomicU64`, `OnceLock<watch::Sender<_>>`, `OnceLock<RwLock<...>>` | Session invalidation broadcast and per-user remembered session crypto cache |
| `DEVICE_WRAP_KEY` | `src/user/store.rs` | `OnceLock<Mutex<Option<SharedSecret>>>` | Process-local remember-me wrap-key cache; double-checked around `oo_device` I/O on first use and cleared when final-account cleanup removes device rows |
| `SESSION` | `src/session/phase.rs` | `GlobalSignal<SessionPhase>` | Auth state machine; transitions via `enter_second_factor`, `complete_admission`, `clear_session`, `abandon_second_factor`, `mutate_authenticated_user`; `complete_admission()` restores account-scoped pending invites for the winning user, while logout/account-switch cleanup funnels through `clear_user_scoped_ui_state()` to drop the active invite/toast/hydration UI |
| `ID_COUNTER`, `INTERNED_IDS`, `DYNAMIC_MODEL_ID_LIMIT_WARNED` | `src/models/pending_operation.rs` | `AtomicU64`, `OnceLock<Mutex<HashSet<&'static str>>>`, `AtomicBool` | Pending-op IDs and interned model-id pool guardrails |

---

## Project Structure

```
src/
├── main.rs                    # App entry, recoverable startup hydration, global signals, router selection, runtime deep-link refresh polling
├── config.rs                  # Centralized tuning constants (validation, crypto, timing, compression, sync, QR, deep links)
├── chat/                      # ALL conversation logic (models, records, watchers, hooks, signals)
│   ├── models/                # Chat data models
│   │   ├── contact.rs         # Contact model
│   │   ├── conversation.rs    # Conversation model + ConversationIndex mutation helper
│   │   ├── feed.rs            # Participant feed + message page models + ArchiveIndex/SeqRange for pagination
│   │   └── manifest.rs        # Manifest, roster, key ring models
│   ├── signal/                # Peer signaling subsystem
│   │   ├── mod.rs             # PeerSignal enum + send_signal, publish_local_route
│   │   ├── routes.rs          # Route lifecycle management
│   │   ├── wire.rs            # Mixed-version peer-signal wire serialization
│   │   └── dispatch.rs        # Sender-proof verification + handle_app_message dispatch
│   ├── storage/               # Local conversation storage, invite persistence, and caching
│   │   ├── mod.rs             # LocalConversation model + pending-invite storage re-exports
│   │   ├── codec.rs           # Cap'n Proto pack/unpack for conversation sub-models
│   │   ├── crud.rs            # Load/save/delete conversations with account scoping
│   │   └── pending_invites.rs # Account-scoped pending invite persistence across restart/logout
│   ├── chat_helpers.rs        # Contact input parsing, structured add-contact flow + input wrapper, retry_pending_contact, durable invite-delivery enqueue
│   ├── hooks.rs               # use_chat_store composition layer (wires send/typing/watch flows + shared chat/head-loading state)
│   ├── message_send_flow.rs   # Message send pipeline (group-aware signaling, sender-signed read/new-data hints, delivery/persist flow, inline send errors)
│   ├── typing_flow.rs         # Typing indicators (throttle/debounce + peer signal fanout, resolving current peers when the cache is cold)
│   ├── watch_lifecycle.rs     # Session-guarded conversation watch lifecycle orchestration with generation invalidation (start/renew/reestablish/stop)
│   ├── invite.rs              # Durable invite accept/ack flow + outbound invite-delivery completion + sender-signed NewData fan-out + session restore/reset helpers
│   ├── manager.rs             # Conversation manager + stateful DHT watch lifecycle
│   ├── record/                # SMPL conversation record operations
│   │   ├── mod.rs             # Public facade, shared constants, subkey math
│   │   ├── bootstrap.rs       # build_local_conversation (caller keypair), bootstrap_conversation_dht
│   │   ├── feed_sync.rs       # sync_conv_feed, archive rotation, manifest/roster/key-ring sync
│   │   ├── hydration.rs       # head-first hydration, reusable archive backfill, hydrate_all_conversations, malformed-key-safe progress
│   │   └── sync_ctx.rs        # ConvSyncCtx, conv_sync_preamble, with_conv_sync_ctx
│   └── watcher.rs             # Incremental DHT ValueChange watcher for conversation records + lazy archive backfill
├── user/                      # Unified user domain (model, auth, identity record, sync, validation, crypto)
│   ├── model.rs               # User struct + sub-structs, Packable trait
│   ├── auth.rs                # Credential verification + staged remember-me / last-active application after full admission
│   ├── onboarding.rs          # Post-registration onboarding flow
│   ├── pairing.rs             # Device pairing prepare flow + staged post-admission local commit with same-identity account-ID reuse
│   ├── password.rs            # Password hashing and verification
│   ├── session_crypto.rs      # Per-user remembered session crypto cache
│   ├── store.rs               # Local user persistence
│   ├── sync_bridge.rs         # User sync bridge (persistence, enqueue, hydration)
│   ├── record.rs              # Identity record CRUD, child record management
│   ├── watcher.rs             # DHT ValueChange watcher for identity records
│   ├── sync_ops.rs            # Identity sync operations (profile, security, children, pointers)
│   ├── sync_models.rs         # SyncProfile, SyncSecurity automerge CRDT models (+ merged identity CRDT types)
│   ├── identity_context.rs    # Identity sync context (profile, security, children, pointers)
│   ├── ctx.rs                 # UserCtx — lightweight user identity snapshot from USER signal
│   ├── validation.rs          # Username/password/PIN/DOB validators, pairing validation
│   ├── crypto.rs              # Session admission, biometric check/enroll; delegates to session_phase
│   ├── pairing_crypto.rs      # Pairing payload encrypt/decrypt, PairingError enum
│   └── codec.rs               # (private) User model serialization codec
├── session/                   # Session lifecycle management
│   ├── epoch.rs               # Session epoch guard, SessionGuard, spawn_session_scoped
│   └── phase.rs               # SessionPhase state machine + centralized user-scoped UI reset on logout/account switch
├── sync/                      # Shared sync infrastructure
│   ├── handler.rs             # Dynamic op + model handler registries for sync dispatch
│   ├── mutate.rs              # Unified mutation API (mutate/load)
│   ├── init.rs                # Table-driven handler registration (identity/child/conversation/system)
│   ├── orchestrator.rs        # Network-change Notify for background tasks
│   ├── pending_ops/           # Queue persistence (split into submodules)
│   │   ├── mod.rs             # Core queue + DLQ operations
│   │   ├── indexes.rs         # Dedup indexes
│   │   └── storage.rs         # TableDB storage layer
│   ├── queue.rs               # Multi-user background drain orchestration
│   ├── queue_policy.rs        # Queue scheduling/prioritization/retry policy helpers
│   └── system_ops.rs          # System sync handlers extracted from init (AppState + directory)
├── storage/                   # Cross-domain storage infrastructure
│   ├── automerge.rs           # Automerge document management (reconcile, merge, hydrate)
│   ├── store_trait.rs         # CrdtModel + DhtSubkey traits for dual-format sync + snapshot-hash currentness markers
│   ├── background_errors.rs   # BACKGROUND_ERRORS signal + report helpers
│   ├── merge_under_lock.rs    # Shared lock/load/merge/save helper for watcher-side local merges
│   ├── snapshots.rs           # Snapshot archive, serialized index maintenance, stale-safe auto-compaction, retention policy, time-travel API
│   ├── sync_status.rs         # SYNC_STATUS signal + queue phase tracking
│   ├── training_status.rs     # TRAINING_STATUS signal for dictionary trainer lifecycle
│   ├── hydration_status.rs     # HYDRATION_STATUS signal for post-pairing hydration progress + reset helper
│   ├── upgrade_status.rs      # UPGRADE_STATUS signal for recompression progress
│   ├── signal_mutation.rs     # Shared macros for status-signal mutation patterns
│   └── migration.rs           # Versioned schema migration registry
├── platform/                  # Platform-specific bridges
│   ├── deep_link.rs           # Deep link / universal link handling; startup capture + runtime refresh-backed pending-route peeks + single-owner typed claims with structured add-contact payloads
│   ├── ffi_boundary.rs        # Shared FFI boundary parsing/normalization helpers
│   ├── qr.rs                  # ShareableQrData and rendering bundle (SVG/WebP + links)
│   ├── device_id.rs           # Persistent app-level device identity (device_id, device_label)
│   ├── qr_scanner.rs          # Cross-platform scanner bridge (WASM camera + native FFI + V4L2 + image decode)
│   ├── qr_scanner_linux.rs    # Linux V4L2 camera capture + rqrr QR decode
│   ├── qr_scanner_mobile.rs   # iOS/macOS/Android native FFI scanner plugin
│   ├── qr_scanner_wasm.rs     # WASM file-picker/camera + canvas decode + rqrr
│   ├── qr_scanner_windows.rs  # Windows MediaCapture + rqrr
│   ├── share.rs               # Platform I/O: clipboard, download, share sheet
│   ├── share_urls.rs          # Share URL builders/parsers, borrowed-or-owned share parsing, multiline canonicalization, token extraction, json_escape
│   └── theme.rs               # Root `<html>` theme attribute sync (typed WASM, eval fallback on native webviews)
├── router/
│   ├── routes.rs              # AuthRoute, OnboardingRoute, Route enums
│   ├── nav_layout.rs          # Reorderable dock navigation
│   ├── nav_item.rs            # NavItemData + NavItemId enum, static NAV_ITEMS array
│   └── helpers.rs             # Route persistence
├── components/
│   ├── auth/                  # Login/signup, device pairing, PIN gate
│   │   ├── attempt_controller.rs # Shared latest-attempt-wins controller for login/pairing async flows
│   │   ├── login_signup.rs    # Reactive credential checks with stale-task cancellation/discard + staged remember-me finalization
│   │   ├── pairing.rs         # Pairing UI (explicit QR generate + pair submit, staged post-admission local commit)
│   │   ├── pairing/flow.rs    # Pairing flow logic: share generation, pairing preparation, error messages
│   │   └── pin_gate.rs        # PIN verification gate with durable cooldown recovery + storage-error handling
│   ├── settings/              # Account/profile/security/snapshots + shared dialog helpers
│   │   ├── account.rs         # Account management page + shared delete-confirm dialog
│   │   ├── profile.rs         # Profile editing page (DOB)
│   │   ├── snapshots.rs       # Data & Backups UI (snapshot history, manual backup, retention settings)
│   │   └── security/          # Security sub-components
│   │       ├── pin_change.rs      # PIN change flow
│   │       ├── password_change.rs # Password change flow
│   │       └── biometric_toggle.rs # Biometric enrollment toggle
│   ├── features/              # TOTP, chat, AI, calendar, calls
│   │   ├── totp.rs            # TOTP setup/management page and QR enrollment flow
│   │   ├── ai.rs              # AI assistant page (placeholder)
│   │   ├── calendar.rs        # Calendar page (placeholder)
│   │   ├── calls.rs           # Voice/video calls page (placeholder)
│   │   └── chat/              # `chat_list.rs` + `conversation_view.rs` + `add_contact.rs` (conversation view surfaces send failures inline)
│   ├── shared/                # CenteredPage, modal dialogs, QR widgets, glitch text, placeholder
│   │   ├── modal_dialog.rs    # Shared modal shell (backdrop, Escape, focus handoff/return)
│   │   ├── qr_acquire_buttons.rs # Reusable camera scan + image upload controls
│   │   ├── qr_scanner_overlay.rs # Fullscreen scanner (WASM getUserMedia, native FFI)
│   │   ├── qr_share_card.rs   # Reusable QR card (download/copy/share bundles)
│   │   ├── shared_widgets.rs  # Shared page primitives (`CenteredPage`, `OrDividerLink`)
│   │   ├── glitch_text.rs     # Animated glitch-styled text component
│   │   ├── placeholder.rs     # Generic placeholder/empty-state widget
│   │   ├── page_not_found.rs  # Route fallback UI with glitch-styled 404 rendering
│   │   └── theme_dropdown.rs  # Reusable theme dropdown (System/Light/Dark)
│   └── overlays/              # Activity bar, activity modal, error toast, post-register
│       ├── activity_bar.rs    # Compact status chip (network + queue/training/upgrade indicators)
│       ├── activity_modal.rs  # Queue + DLQ timeline with background-task detail
│       ├── activity_panels.rs # Activity sub-panels (stats, background tasks, errors)
│       ├── activity_timeline_row.rs # Pending/DLQ timeline rows + retry/dismiss actions
│       ├── deep_link_toast.rs # Auto-dismiss success toast with undo for deep-link actions + reset helper
│       ├── error_toast.rs     # Transient error toast notifications
│       └── post_register/     # Post-registration onboarding
│           ├── mod.rs         # Orchestrator + route handoff helpers
│           └── steps.rs       # Step components (Terms, DOB, PIN, Biometrics, Complete)
├── helpers/                    # Remaining cross-domain utilities
│   ├── about.rs               # Build metadata (version, commit hash) from `shared/about.json`
│   ├── crypto/                # Encryption (user-specific crypto moved to `src/user/crypto.rs`)
│   │   └── encryption.rs      # App pepper, AEAD encrypt/decrypt, password-derived DHT secret helpers
│   ├── validation/            # Shared validation rules (user-specific validators moved to `src/user/validation.rs`)
│   │   └── totp.rs            # TOTP URI validation (parse, decode, generate)
│   ├── async_utils.rs         # Cross-platform time + sleep helpers (WASM-safe)
│   ├── time.rs                # Chrono-backed calendar/date helpers (DOB + local timestamp formatting)
│   ├── capnp.rs               # Cap'n Proto pack/unpack helpers
│   ├── hooks.rs               # Reusable Dioxus hooks (countdown timer)
│   ├── network.rs             # Network status monitoring (NetworkStatus type)
│   ├── store_lock.rs          # Per-key async mutex for serializing local record mutations
│   └── totp.rs                # TOTP generation/validation helpers
├── models/
│   ├── totp.rs                # TOTP token model
│   ├── app_state.rs           # Navigation state
│   └── pending_operation.rs   # Sync queue operation model
├── compression/
│   ├── codec.rs               # Structured-versioned/plain-raw zstd + pooled contexts
│   ├── patterns.rs            # Pattern extraction for dictionary training
│   ├── recompression.rs       # Recount + migrate old-version structured rows while retaining historical dict blobs locally
│   ├── samples.rs             # Sample collection for dictionary training
│   ├── trainer.rs             # Background dictionary training (1hr min)
│   └── training_queue/        # Training queue persistence + CRDT sync
│       ├── mod.rs             # Core training queue logic
│       ├── patterns.rs        # Pattern extraction for queue entries
│       ├── persistence.rs     # TableDB persistence layer
│       └── serialization.rs   # Cap'n Proto serialization
├── veilid/
│   ├── core/                  # API lifecycle, update callbacks
│   │   ├── api.rs             # get_veilid_api, veilid_shutdown
│   │   ├── keys.rs            # Record-key parsing helpers (parse_record_key)
│   │   └── updates.rs         # Veilid update ingress + attachment/network handling
│   ├── config.rs              # Platform-specific Veilid data directory selection
│   ├── startup.rs             # Pre-network initialization (compression + samples)
│   ├── store.rs               # Generic DHT CRUD (compress + encrypt)
│   ├── change_dispatcher.rs   # DHT ValueChange routing
│   ├── dict_sync.rs           # Dictionary synchronization (subkeys 5–7: meta + current blob + retained bundle)
│   ├── sync_manager.rs        # DHT record open/close lifecycle
│   └── table_store.rs         # Local key-value storage with handle caching, per-table init locks, and row-level write locks
└── schemas/                   # Cap'n Proto schema files
    ├── user.capnp
    ├── chat.capnp
    ├── group_chat.capnp           # Manifest, roster, feed, message page schemas
    ├── totp.capnp
    ├── pending_operation.capnp
    ├── app_state.capnp
    ├── local_conversation.capnp
    └── learned_samples.capnp
landing/                       # Astro static site → oo-app.pages.dev
├── src/lib/share-route.ts     # Shared landing `/c/*` `/p/*` parsing + deep-link builders
├── src/pages/                 # /, /privacy/, /terms/ + client-side `/c/*` `/p/*` fallback rendering (legacy `#c/` `#p/` still readable)
├── public/.well-known/        # Apple/Android app association files
└── dist/                      # Build output (deployed to Cloudflare Pages)
```

### Boundary Guardrails

- `src/helpers/` is for remaining cross-domain utilities (`crypto/`, `validation/`, hooks, network, store lock, async utils). Platform bridges live in `src/platform/`, storage/sync infrastructure in `src/storage/`, session management in `src/session/`. If logic is specific to one domain, keep it in that domain module.
- Avoid broad utility buckets; prefer small, purpose-specific helper modules with clear owners and call sites.
- `src/user/` should route cross-file behavior through internal service boundaries:
  - crypto-sensitive transforms in `crypto.rs` (admission, biometrics) and `pairing_crypto.rs` (pairing payload)
  - session/auth state transitions in `auth.rs`
  - persistence and queue handoff in `store.rs`, `sync_bridge.rs`
  - identity record ops in `record.rs`, `sync_ops.rs`
  - validation in `validation.rs`
- Keep orchestrators thin: they coordinate these boundaries, but should not become new catch-all implementation files.

---

## App Pepper (`OO_APP_PEPPER`)

Auth key derivation uses an app-level pepper compiled into the binary via `option_env!("OO_APP_PEPPER")`. The pepper is loaded from `.env` by `dotenvx` at build time — never commit it to source control.

```bash
# .env must contain OO_APP_PEPPER=<your-secret>
dotenvx run -- cargo build --release
```

If the pepper is missing at compile time, password hashing falls back to no pepper, which weakens the security model. Always ensure `.env` is present and populated before building.

---

## Deep-Dive Documentation

| Document | Contents |
|----------|----------|
| [docs/dht-architecture.md](docs/dht-architecture.md) | Identity record subkey map, child record registry, SMPL conversation layout, encryption pipeline |
| [docs/sync-pipeline.md](docs/sync-pipeline.md) | Offline-first sync queue, IdentityContext dispatch, retry/DLQ, conversation sync |
| [docs/watch-system.md](docs/watch-system.md) | DHT ValueChange watches, ConversationManager lifecycle, change dispatcher |
| [docs/peer-signaling.md](docs/peer-signaling.md) | PeerSignal wire format, private route lifecycle, group-aware signal delivery |
| [docs/concurrency.md](docs/concurrency.md) | Session epoch guard, store locks, spawn patterns, GlobalSignal safety |
| [docs/compression.md](docs/compression.md) | Versioned zstd, dictionary training pipeline, cross-device dictionary sync |
| [docs/ui-conventions.md](docs/ui-conventions.md) | Tailwind/DaisyUI guidance, CSS-first interaction patterns, and page sizing convention |

## Contributing

See [AGENTS.md](AGENTS.md) for coding conventions, lint configuration, architectural patterns, and AI agent instructions.
