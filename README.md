# oo

A local-first, decentralized, peer-to-peer, distributed, agentic, reactive AI platform.

**Author:** Debanjan Basu
**Platforms:** Desktop (macOS / Linux / Windows) · Web (WASM) · Mobile (iOS / Android)
**Rust:** Nightly 1.96.0+ (edition 2024) · **Default feature:** `mobile`

---

## Features

- **Authentication** — Username/password signup, remember-me, multi-factor (PIN + biometrics)
- **TOTP Authenticator** — Add and manage 2FA tokens via QR scan or manual entry
- **P2P Chat** — End-to-end encrypted group-capable conversations (1:1 is a 2-member group) with 3-layer DHT architecture (manifest → participant feed → message pages), direct peer signaling (typing, read receipts, message nudges via Veilid `app_message`), and contact management via QR or manual exchange
- **Device Pairing** — Scan a QR code + enter a 6-digit PIN to sync identity across devices
- **Settings** — Profile (date of birth), Security (PIN, password, biometrics), Account (delete)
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
| Styling | Tailwind CSS v4 + DaisyUI + `@iconify/tailwind4` | Design system (`bumblebee` theme) |
| Network | Veilid | Decentralized P2P networking and DHT storage |
| Serialization | recapn (Cap'n Proto) | Binary encoding for TableDB and DHT |
| Conflict resolution | automerge + autosurgeon | CRDT-based cross-device sync |
| Encryption | Veilid crypto (AEAD + Argon2) | End-to-end encrypted storage |
| Compression | zstd (level 22) | Trained dictionaries across 3 domains |

### Data Pipeline

Every mutation follows one path:

```
 ┌─────────────┐    ┌──────────────────┐    ┌─────────────────┐    ┌───────────┐
 │  Serialize   │───▶│  Save to local   │───▶│  Enqueue         │───▶│ Background│
 │  (Cap'n Proto)│    │  (Veilid TableDB)│    │  PendingOperation│    │ DHT sync  │
 └─────────────┘    └──────────────────┘    └─────────────────┘    └─────┬─────┘
                                                                         │
                                                              ┌──────────▼──────────┐
                                                              │ Success → done       │
                                                              │ Fail (5x) → DLQ     │
                                                              └─────────────────────┘
```

The drain loop in `sync_queue.rs` builds a single `DhtContext` per operation (user + key + keypair + secret) and dispatches through its methods: `sync_subkey`, `sync_child`, `sync_feed_messages`, `sync_manifest`, `sync_roster`, `sync_pointers`, `write_keypair`, `publish_dicts`.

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
| 5 | Active route blob (current device's private route for `app_message` delivery) + Dictionary metadata (`dict_version`) | Automerge CRDT |
| 6 | Chat dictionary blob | Encrypt-only (no dict-compression) |
| 7 | Structured dictionary blob | Encrypt-only (no dict-compression) |
| 8–15 | Reserved | — |

Subkey 4 acts as a dynamic registry enabling near-infinite growth beyond the 8 KB record limit. Features resolve child record keys via `dht_sync::resolve_child_key_for::<T>()`.

### Conversation Records (3-Layer Architecture)

Conversations use a group-capable 3-layer DHT model. 1:1 chats are 2-member groups with no special case. Messages live only in participant-owned feeds, never in shared records. Clients merge all active feeds locally by timestamp. Message ID = `feed_key:seq`.

| Record | Schema | Owner | Subkeys |
|--------|--------|-------|---------|
| **Conversation Manifest** | DFLT(4) | Creator's identity keypair | 0 = `ConversationManifest` (title, kind, owner_identity_key, created_at) · 1 = `ConversationRoster` (members list with feed_key, role, status per member) |
| **Participant Feed** | DFLT(2) | Member's identity keypair | 0 = `ParticipantFeedMeta` (last_seq, head_page_key, last_message_at) |
| **Message Page** | DFLT(1) | Member's identity keypair | 0 = `MessagePage` (messages Vec, prev_page_key backward link, page_seq_start/end). Target ~24 KB/page. |

---

## Security Model

| Mechanism | Detail |
|-----------|--------|
| Password hashing | Argon2 with app-level pepper (`OO_APP_PEPPER`, compiled via `option_env!`) |
| Storage encryption | AEAD encryption on every DHT subkey with password-derived `SharedSecret` |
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
  → compress (zstd level 22, domain-specific dictionary)
  → encrypt (AEAD with SharedSecret)
  → store locally (Veilid TableDB)
  → enqueue PendingOperation (persisted, dedup-on-enqueue via BTreeSet indexes)
  → background drain loop wakes (OnceLock<Notify> + ProcessingGuard RAII)
  → build DhtContext → dispatch by OpType
  → success: mark done
  → failure after 5 retries: move to Dead Letter Queue (persisted, retryable from UI)
```

Remote updates arrive via `dht_watcher.rs` DHT ValueChange watches and are merged using Automerge CRDTs (models derive `Reconcile` + `Hydrate` via autosurgeon).

---

## Compression

Three trained dictionary domains, all at zstd level 22:

| Domain | Subkeys | Content |
|--------|---------|---------|
| Structured | 0, 1, 2, 4, TOTP children | Profile, security, app state, pointers — JSON-like patterns |
| Chat | Feed messages, manifests, rosters | Chat text patterns |
| Plain | 3 (keypair blob) | No trained dictionary, raw zstd |

Dictionaries are generated from samples in `src/bin/sample_generator.rs`, synced to DHT subkeys 5–7, and versioned for cross-device compatibility. A background trainer (`dict_trainer.rs`) rebuilds dictionaries at minimum 1-hour intervals. The recompression manager migrates data compressed with older dictionary versions.

---

## Global Signals

All signals are `GlobalSignal`s that require the Dioxus runtime (access via `spawn`, not `tokio::spawn`).

| Signal | Type | Purpose |
|--------|------|---------|
| `USER` | `Option<User>` | Current authenticated user |
| `PENDING_USER` | `Option<User>` | User awaiting PIN verification |
| `NAV_BAR_ITEMS` | `Vec<NavItem>` | Reorderable navigation dock items |
| `LAST_ACTIVE_ROUTE` | `Option<Route>` | Route restoration across sessions |
| `NETWORK_STATUS` | `VeilidStateAttachment` | Veilid attachment state |
| `CONVERSATION_META` | `HashMap<String, ConversationMetaSnapshot>` | DHT watcher + `app_message` updates: `(read_up_to, read_at, typing_at)` per conversation — `typing_at` is ephemeral (set via `app_message`, not persisted to DHT) |
| `WATCHED_CONVERSATIONS` | `HashSet<String>` | Active manifest watch set |
| `ACTIVE_FEED_WATCHES` | `HashMap<String, String>` | Feed watches for the active conversation (`feed_key` → `manifest_key`), populated on mount, drained on unmount |
| `SYNC_STATUS` | `SyncStatus` | Pending sync count + processing flag |
| `SHOW_ACTIVITY_MODAL` | `bool` | Activity overlay visibility |

---

## Project Structure

```
src/
├── main.rs                    # App entry, global signals, router selection
├── router/
│   ├── routes.rs              # AuthRoute, OnboardingRoute, Route enums
│   ├── nav_layout.rs          # Reorderable dock navigation
│   ├── account_layout.rs      # Account settings layout
│   └── helpers.rs             # Route persistence
├── components/
│   ├── auth/                  # Login/signup, device pairing, PIN gate
│   ├── settings/              # Account, profile, security (PIN/password/biometrics)
│   ├── features/              # TOTP, chat, AI, calendar, calls
│   ├── shared/                # CenteredPage, QR widgets, glitch text, placeholder
│   └── overlays/              # Activity bar, sync modal, error toast, post-register
├── helpers/
│   ├── crypto/                # Encryption, pairing, auth, biometrics
│   ├── platform/              # QR scanner, share, deep links (platform-specific)
│   ├── sync/                  # Store traits (DhtSyncable), sync status, automerge
│   ├── validation/            # Login/signup + post-register validation
│   ├── session.rs             # Session epoch guard for stale async task cancellation
│   ├── store_lock.rs          # Per-key async mutex for serializing local record mutations
│   ├── chat_hooks.rs          # use_chat_store hook: messages, typing, send/watch
│   └── chat.rs                # Contact input parsing, add-contact flow
├── models/
│   ├── user/                  # User model, auth, password, pairing, session crypto
│   ├── chat/                  # Contacts, conversations, manifests, feeds, messages
│   ├── totp.rs                # TOTP token model
│   ├── sync.rs                # CRDT types (SyncProfile, SyncSecurity, SyncPointers)
│   ├── app_state.rs           # Navigation state
│   └── pending_operation.rs   # Sync queue operation model
├── compression/
│   ├── codec.rs               # Versioned zstd with trained dictionaries
│   ├── patterns.rs            # Pattern extraction for dictionary training
│   ├── recompression.rs       # Migrate old-version compressed data
│   ├── samples.rs             # Sample collection for dictionary training
│   ├── trainer.rs             # Background dictionary training (1hr min)
│   └── training_queue.rs      # Training queue persistence + CRDT sync
├── queue/
│   ├── context.rs             # Universal sync context + drain methods
│   ├── orchestrator.rs        # System state machine via watch channel
│   ├── pending_ops.rs         # Queue persistence with dedup indexes + DLQ
│   └── sync_queue.rs          # Background drain loop with retry
├── veilid/
│   ├── core/                  # API lifecycle, update callbacks, watches
│   │   ├── api.rs             # get_veilid_api, veilid_shutdown
│   │   ├── updates.rs         # Veilid update callback + attachment handler
│   │   ├── app_message.rs     # PeerSignal dispatch
│   │   ├── invite.rs          # Conversation invite/join handlers
│   │   └── watches.rs         # DHT watch lifecycle (watch/unwatch/renew)
│   ├── dht_sync/              # Identity + chat DHT sync
│   │   ├── identity.rs        # Identity record CRUD, child records
│   │   └── chat_records.rs    # Manifest, roster, feed CRUD
│   ├── dht_watcher/           # Real-time DHT change handlers
│   │   ├── identity_watcher.rs # Identity pull + merge
│   │   └── chat_watcher.rs    # Feed + manifest change handlers
│   ├── peer_signal.rs         # Direct peer signaling via app_message
│   ├── dht_store.rs           # Generic DHT CRUD (compress + encrypt)
│   ├── dict_sync.rs           # Dictionary synchronization (subkeys 5–7)
│   ├── sync_manager.rs        # DHT record open/close lifecycle
│   └── table_store.rs         # Local key-value storage with handle caching
└── schemas/                   # Cap'n Proto schema files
    ├── user.capnp
    ├── chat.capnp
    ├── group_chat.capnp           # Manifest, roster, feed, message page schemas
    ├── totp.capnp
    ├── pending_operation.capnp
    ├── app_state.capnp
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

## Contributing

See [AGENTS.md](AGENTS.md) for coding conventions, lint configuration, architectural patterns, and AI agent instructions.
