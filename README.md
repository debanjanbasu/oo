# oo

A local-first, decentralized, peer-to-peer, distributed, agentic, reactive AI platform.

**Author:** Debanjan Basu
**Platforms:** Desktop (macOS / Linux / Windows) · Web (WASM) · Mobile (iOS / Android)
**Rust:** Nightly 1.96.0+ (edition 2024) · **Default feature:** `mobile`

---

## Features

- **Authentication** — Username/password signup, remember-me, multi-factor (PIN + biometrics)
- **TOTP Authenticator** — Add and manage 2FA tokens via QR scan or manual entry
- **P2P Chat** — End-to-end encrypted group-capable conversations (1:1 is a 2-member group) using a single SMPL DHT record per conversation (owner subkeys + per-member subkeys), direct peer signaling (typing, read receipts, message nudges via Veilid `app_message`), and contact management via QR/manual exchange where **Copy** stays compact (`oo:username#dht_key`) and **Share** sends a richer QR + multiline bundle
- **Device Pairing** — Scan a QR code + enter a 6-digit PIN to sync identity across devices, with eager conversation hydration (`hydrate_all_conversations` pulls all key rings, manifests, rosters, and message history from DHT; each conversation batches encrypted subkey reads per record-open). **Copy** uses deep-link-only (`oo://pair?data=...`); **Share** sends QR image + multiline pairing details bundle (PIN, links, raw payload, remaining time)
- **Settings** — Profile (date of birth), Security (PIN, password, biometrics), Account (delete)
- **Data & Backups** — Time-travel snapshots with auto-compaction (16 KB threshold), configurable retention policy (30/90 days or forever), snapshot browser UI
- **Activity & Recovery** — Activity bar + modal for network quality, queue depth, dead-letter retry/dismiss actions, dictionary training, and recompression progress
- **QR Workflows** — Shared QR scan/upload/share components used across pairing, contacts, and TOTP setup
- **AI** — Placeholder (coming soon)
- **Calendar** — Placeholder (coming soon)
- **Calls** — Placeholder (coming soon)

---

## Quick Start

### Prerequisites

- [Rust](https://rustup.rs) (nightly 1.96.0+)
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

Desktop:

```bash
dotenvx run -- ~/.cargo/bin/dx serve --platform desktop
```

Web (requires LLVM):

```bash
dotenvx run -- ~/.cargo/bin/dx serve --platform web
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

The drain loop in `sync/queue.rs` processes ops for **all local users** (active user prioritized first via stable sort), builds a single `DhtContext` per operation (user + key + keypair + secret), and dispatches via the dynamic handler registry (`sync/handler.rs`). Handlers are registered at startup in `sync/init.rs`. Automerge DHT writes use `reconcile_write` / `reconcile_write_open` helpers in `veilid/store.rs` (load → reconcile → store in one call).

---

## User Flows

Three route enums switch based on authentication state:

### 1. AuthRoute (unauthenticated)

Login / Signup → Device Pairing

### 2. OnboardingRoute (needs setup)

PostRegister → Set PIN → Accept terms → Enter date of birth

### 3. Route (authenticated)

AI (default) · TOTP · Chat · Calendar · Calls · Account settings

- `NavLayout` wraps authenticated routes with a reorderable dock navigation bar
- `AccountLayout` wraps account sub-pages (Profile, Security, Pairing)

### Signup Flow

```
Password → Argon2 hash (+ pepper) → generate keypair → save locally
  → enqueue CreateIdentity → PostRegister onboarding → PIN setup → main app
```

### Login Flow

```
Check credentials → decrypt keypair → biometric check (if enabled)
  → PIN gate (if biometric fails/unavailable) → hydrate user + sync
```

### Pairing + Contact Input Normalization

- Pairing intake accepts any of: deep link (`oo://pair?data=...`), landing redirect (`https://oo-app.pages.dev/#p/...`), or raw payload.
- Add-contact intake accepts compact identity (`oo:username#dht_key`), landing redirect (`#c/{username}/{dht_key}`), encoded deep link (`oo://chat?data=...`), and raw `username|dht_key`.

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
| 6 | Trained dictionary blob | Encrypt-only (no dict-compression) |
| 7 | Reserved (formerly structured dictionary) | — |
| 8 | Active route blob (current device's private route for `app_message` delivery) | Unencrypted, timestamped |
| 9–15 | Reserved | — |

Subkey 4 acts as a dynamic registry enabling near-infinite growth beyond the 8 KB record limit. Features resolve child record keys via `identity::record::resolve_child_key_for_id()`.

### Conversation Records (SMPL Architecture)

Conversations use a single `DHTSchema::smpl(3, members)` record per conversation. 1:1 chats are 2-member groups with no special case. The owner gets 3 subkeys (o_cnt=3); each member gets 2 subkeys. Messages live in participant-owned subkeys within the SMPL record. Clients merge all active feeds locally by timestamp.

| Subkey range | Writer | Contents |
|--------------|--------|----------|
| **0–2** (owner) | Creator's identity keypair | 0 = `ConversationManifest` (title, kind, owner_identity_key, created_at) · 1 = `ConversationRoster` (members list with role, status per member) · 2 = `ConversationKeyRing` (per-member DH-wrapped conversation key) |
| **3 + (i×2)** | Member _i_'s identity keypair | Feed meta (`ParticipantFeedMeta`: last_seq, last_message_at) |
| **3 + (i×2) + 1** | Member _i_'s identity keypair | Head page (`MessagePage`: messages Vec, page_seq_start/end). Target ~24 KB. |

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
| Device pairing | QR code with base64url-encoded `RecordKey` + 6-digit PIN verification |
| Deep links | `oo://pair?data=<base64url>` registered in `Info.plist` |

All data at rest and in transit is encrypted. The pepper is injected at build time from `.env` via `dotenvx` and must never be committed.

---

## Sync Pipeline

```
Local mutation
  → serialize (Cap'n Proto packed)
  → compress (zstd level 22, trained dictionary)
  → encrypt (AEAD with SharedSecret)
  → store locally (Veilid TableDB)
  → enqueue PendingOperation (persisted, dedup-on-enqueue via BTreeSet indexes)
  → background drain loop wakes (OnceLock<Notify> + ProcessingGuard RAII)
  → drain ops for ALL local users (active user prioritized via stable sort)
  → build DhtContext per op → dispatch by OpType
  → success: mark done
  → failure after 5 retries: move to Dead Letter Queue (persisted, retryable from UI)
```

Remote updates arrive via DHT ValueChange watches (`identity/watcher.rs`, `chat/watcher.rs`) and are merged using native `doc.merge()` in `pull_and_merge` (models derive `Reconcile` + `Hydrate` via autosurgeon). Auto-compaction archives snapshots when docs exceed 16 KB.

---

## Compression

Two compression domains, both at zstd level 22:

| Domain | Subkeys | Content |
|--------|---------|---------|
| Structured | 0, 1, 2, 4, TOTP children, feed messages, manifests, rosters | All application data — profile, security, app state, pointers, chat |
| Plain | 3 (keypair blob) | No trained dictionary, raw zstd |

A single trained dictionary serves all structured data (subkey 6). Dictionaries are generated from samples in `src/bin/sample_generator.rs`, synced to DHT subkey 6, and versioned for cross-device compatibility. A background trainer (`trainer.rs`) rebuilds dictionaries at minimum 1-hour intervals. The recompression manager migrates data compressed with older dictionary versions.

---

## Global Signals

All signals are `GlobalSignal`s that require the Dioxus runtime (access via `spawn`, not `tokio::spawn`).

| Signal | Type | Purpose |
|--------|------|---------|
| `USER` | `Option<User>` | Current authenticated user |
| `PENDING_USER` | `Option<User>` | User awaiting PIN verification |
| `NAV_BAR_ITEMS` | `Vec<NavItemData>` | Reorderable navigation dock items |
| `LAST_ACTIVE_ROUTE` | `String` | Route restoration across sessions |
| `THEME` | `String` | UI theme preference (`"system"`, `"light"`, `"dark"`) — persisted in `AppState` and synced via DHT |
| `NETWORK_STATUS` | `NetworkStatus` | Veilid attachment state |
| `CONVERSATION_META` | `HashMap<Arc<str>, ConversationMetaSnapshot>` | DHT watcher + `app_message` updates per conversation: `read_up_to`, `read_at`, `typing_at`, `typers_count`, and `typing_peers` (ephemeral typing state from `app_message`, not persisted to DHT) |
| `SYNC_STATUS` | `SyncPhase` | Queue phase (`Idle`, `Processing`, `Drained`) with pending + dead-letter counts |
| `TRAINING_STATUS` | `TrainingState` | Dictionary trainer state (`InProgress` or `Idle { last_trained_epoch_ms }`) |
| `UPGRADE_STATUS` | `UpgradeState` | Recompression migration progress (`domain`, `total`, `completed`) |
| `SHOW_ACTIVITY_MODAL` | `bool` | UI-local activity modal visibility state (`components/overlays/mod.rs`) |

`SYNC_STATUS`, `TRAINING_STATUS`, and `UPGRADE_STATUS` are declared in `helpers/sync/` and power the `ActivityBar` / `ActivityModal` operational UI.

`RetentionPolicy` (Days30 / Days90 / Forever) is stored inside `SyncAppState` and synced across devices via DHT — not a standalone global signal.

---

## Project Structure

```
src/
├── main.rs                    # App entry, global signals, router selection
├── chat/                      # ALL conversation logic (models, records, watchers, hooks, signals)
│   ├── chat_helpers.rs        # Contact input parsing, add-contact flow
│   ├── contact.rs             # Contact model
│   ├── conversation.rs        # Conversation model + ConversationIndex mutation helper
│   ├── feed.rs                # Participant feed + message page models
│   ├── hooks.rs               # use_chat_store hook: messages, typing, send/watch
│   ├── invite.rs              # Conversation invite/join handlers
│   ├── local_store.rs         # Chat local storage helpers
│   ├── manager.rs             # Conversation manager + DHT watch lifecycle
│   ├── manifest.rs            # Manifest, roster, key ring models
│   ├── record.rs              # SMPL conversation record CRUD + shared conv sync preamble + hydrate_conversation/hydrate_all_conversations
│   ├── signal.rs              # Direct peer signaling, route management, app_message dispatch
│   └── watcher.rs             # DHT ValueChange watcher for conversation records
├── identity/                  # Identity record sync (context, CRUD, watcher, CRDT models)
│   ├── context.rs             # Identity sync context (profile, security, children, pointers)
│   ├── models.rs              # CRDT types (SyncProfile, SyncSecurity, SyncPointers)
│   ├── record.rs              # Identity record CRUD, child record management
│   └── watcher.rs             # DHT ValueChange watcher for identity records
├── sync/                      # Shared sync infrastructure
│   ├── model.rs               # CrdtModel trait (unified model for core + plugins)
│   ├── storage.rs             # Generic load/save/sync/pull_and_merge ops for CrdtModel types
│   ├── handler.rs             # Dynamic op + model handler registries for sync dispatch
│   ├── mutate.rs              # Unified mutation API (mutate/load)
│   ├── init.rs                # Table-driven op/model handler registration at startup
│   ├── orchestrator.rs        # Network-change Notify for background tasks
│   ├── pending_ops.rs         # Queue persistence with dedup indexes + DLQ
│   └── queue.rs               # Multi-user background drain loop with retry
├── router/
│   ├── routes.rs              # AuthRoute, OnboardingRoute, Route enums
│   ├── nav_layout.rs          # Reorderable dock navigation
│   ├── account_layout.rs      # Account settings layout
│   ├── nav_item.rs              # NavItemData + NavItemId enum, static NAV_ITEMS array
│   └── helpers.rs             # Route persistence
├── components/
│   ├── auth/                  # Login/signup, device pairing, PIN gate
│   │   ├── login_signup.rs    # Reactive credential checks + inline create-user action
│   │   └── pairing.rs         # Pairing UI (QR/deep-link copy-share, scan/import, PIN+password verify)
│   ├── settings/              # Account, profile, security (PIN/password/biometrics), snapshots (data & backups)
│   │   └── security/          # Security sub-components (`pin_change.rs`, `biometric_toggle.rs`, `password_change.rs`)
│   ├── features/              # TOTP, chat, AI, calendar, calls
│   │   ├── totp.rs            # TOTP setup/management page and QR enrollment flow
│   │   └── chat/              # `chat_list.rs` + `conversation_view.rs` (contacts list + message timeline)
│   ├── shared/                # CenteredPage, QR widgets, glitch text, placeholder
│   │   ├── qr_acquire_buttons.rs # Reusable camera scan + image upload controls
│   │   ├── qr_scanner_overlay.rs # Fullscreen scanner (WASM getUserMedia, native FFI)
│   │   ├── qr_share_card.rs   # Reusable QR card (download/copy/share bundles)
│   │   ├── shared_widgets.rs  # Shared page primitives (`CenteredPage`, `OrDividerLink`)
│   │   └── page_not_found.rs  # Route fallback UI with glitch-styled 404 rendering
│   └── overlays/              # Activity bar, activity modal, error toast, post-register
│       ├── activity_bar.rs    # Compact status chip (network + queue/training/upgrade indicators)
│       ├── activity_modal.rs  # Queue + DLQ timeline with background-task detail
│       ├── activity_timeline_row.rs # Pending/DLQ timeline rows + retry/dismiss actions
│       └── post_register.rs   # Post-registration success overlay + route handoff helpers
├── helpers/
│   ├── crypto/                # Encryption, pairing, auth, biometrics
│   ├── platform/              # QR scanner/rendering, native sharing, deep links (platform-specific)
│   │   ├── qr.rs              # `ShareableQrData` and rendering bundle (SVG/PNG + links)
│   │   ├── qr_scanner.rs      # Cross-platform scanner bridge (WASM camera + native FFI + image decode)
│   │   └── share.rs           # Copy/share/download helpers + invite URL/deep-link builders
│   ├── sync/                  # CrdtModel storage helpers, snapshots, sync/training/upgrade status signals
│   │   ├── sync_status.rs     # Queue phase + pending/dead-letter counts (`SYNC_STATUS`)
│   │   ├── training_status.rs # Dictionary training state (`TRAINING_STATUS`)
│   │   └── upgrade_status.rs  # Recompression progress (`UPGRADE_STATUS`)
│   ├── validation/            # Shared login/signup/password validation rules
│   │   └── login_signup.rs    # Username + password validators reused across auth/security flows
│   ├── async_utils.rs          # Cross-platform time + sleep helpers (WASM-safe)
│   ├── capnp.rs               # Cap'n Proto pack/unpack helpers
│   ├── hooks.rs               # Reusable Dioxus hooks (countdown timer)
│   ├── migration.rs            # Versioned schema migration registry
│   ├── network.rs             # Network status monitoring (NetworkStatus type)
│   ├── session.rs             # Session epoch guard, SessionGuard, spawn_session_scoped — stale async task cancellation
│   ├── store_lock.rs          # Per-key async mutex for serializing local record mutations
│   ├── totp.rs                # TOTP generation/validation helpers
│   └── user_ctx.rs            # UserCtx — lightweight user identity snapshot from USER signal
├── models/
│   ├── user/                  # User model (sub-structs + Packable trait), auth, password, pairing, session crypto
│   ├── totp.rs                # TOTP token model
│   ├── app_state.rs           # Navigation state
│   └── pending_operation.rs   # Sync queue operation model
├── compression/
│   ├── codec.rs               # Versioned zstd with trained dictionaries
│   ├── patterns.rs            # Pattern extraction for dictionary training
│   ├── recompression.rs       # Migrate old-version compressed data
│   ├── samples.rs             # Sample collection for dictionary training
│   ├── trainer.rs             # Background dictionary training (1hr min)
│   └── training_queue.rs      # Training queue persistence + CRDT sync
├── veilid/
│   ├── core/                  # API lifecycle, update callbacks
│   │   ├── api.rs             # get_veilid_api, veilid_shutdown
│   │   └── updates.rs         # Veilid update callback + attachment handler
│   ├── config.rs              # Platform-specific Veilid data directory
│   ├── startup.rs             # Pre-network initialization (compression + samples)
│   ├── store.rs               # Generic DHT CRUD (compress + encrypt)
│   ├── change_dispatcher.rs   # DHT ValueChange routing
│   ├── dict_sync.rs           # Dictionary synchronization (subkeys 5–6: meta + blob)
│   ├── sync_manager.rs        # DHT record open/close lifecycle
│   └── table_store.rs         # Local key-value storage with handle caching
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
├── src/pages/                 # /, /privacy/, /terms/ + client-side #c/ #p/ handlers
├── public/.well-known/        # Apple/Android app association files
└── dist/                      # Build output (deployed to Cloudflare Pages)
```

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
