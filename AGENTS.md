When installing any tool or dependency, ALWAYS search the internet for the latest version first. Do not rely on stale snippets or outdated documentation.

# Documentation & Code Lookup Preference

**ALWAYS prefer checking the library source code first** when understanding APIs or behavior:
1. For Dioxus: Check `dioxus/packages/` in the git repo for actual implementation
2. For Veilid: Check `veilid-core/src/` in the crate for actual API signatures
3. For other dependencies: Check `crates.io` latest version, then `docs.rs`, then source

When docs conflict with code, **code wins**. Official examples in the repository take precedence over written documentation.

You are an expert [Dioxus](https://dioxuslabs.com/learn) assistant. Prefer the latest official docs and repository examples over stale snippets. Avoid removed legacy APIs like `cx`, `Scope`, and `use_state`.

Provide concise code examples with detailed descriptions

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
* **Security**: End-to-end AEAD encryption with Argon2 password hashing

## Storage Architecture

The application uses a hybrid storage approach combining local and distributed storage:

### Local Storage (Table Store)
* **User Profiles**: Encrypted user data stored locally in Veilid's TableDB with automatic zstd compression
* **Session Data**: Active user sessions and temporary data with automatic zstd compression
* **Configuration**: App settings and preferences with automatic zstd compression

### Distributed Storage (DHT)
* **Identity Records**: DFLT(16) records containing user profile, security settings, app state, encrypted keypair, and pointers to child records with automatic zstd compression
* **Feature Registry**: Subkey 4 maps feature IDs to dedicated child DHT records
* **Keypair Storage**: AES-encrypted keypairs stored in compressed format with zstd
* **Directory Service**: Mapping of usernames to identity record keys with automatic zstd compression

## DHT Record Structure

Each user identity is stored in a DFLT(16) record with the following subkeys:
* **Subkey 0**: Profile data (username, date of birth, terms acceptance) - automerge CRDT
* **Subkey 1**: Security settings (PIN hash, biometrics flag) - automerge CRDT
* **Subkey 2**: App state (navigation order) - automerge CRDT
* **Subkey 3**: Encrypted keypair blob (already password-encrypted, stored compressed)
* **Subkey 4**: Feature Registry (TOTP, Chat, future features) - automerge CRDT map
* **Subkey 5**: Dictionary metadata (automerge CRDT with `dict_version`)
* **Subkey 6**: Chat dictionary blob (encrypt-only, no dict-compression)
* **Subkey 7**: Structured dictionary blob (encrypt-only, no dict-compression)
* **Subkeys 8–15**: Reserved for future use

### Feature Resolution
Features resolve their remote storage via `dht_sync::resolve_child_key_for::<T>()`, which transparently checks the Subkey 4 Registry and handles record creation or migration as needed.

All data is automatically compressed with zstd at level 22 before encryption and storage.

## Key Components

* `veilid/veilid_core.rs` - Veilid initialization and lifecycle management
* `veilid/config.rs` - Platform-specific Veilid data directory
* `veilid/startup.rs` - Pre-network initialization (compression + samples)
* `veilid/dht_store.rs` - Generic DHT CRUD (compress + encrypt internally; encrypt-only variants for dictionary blobs)
* `veilid/dht_sync.rs` - Identity-specific layer with automerge
* `veilid/dht_watcher.rs` - DHT ValueChange watcher for remote updates
* `veilid/table_store.rs` - Local key-value storage with compression and handle caching
* `veilid/sync_manager.rs` - Background sync orchestrator with watch channel
* `veilid/sync_queue.rs` - Drain-loop sync queue with `OnceLock<Notify>` + `ProcessingGuard` RAII
* `veilid/dict_sync.rs` - DHT dictionary synchronization (subkeys 5-7)
* `veilid/dict_trainer.rs` - Background dictionary training (1hr min interval)
* `veilid/dht_context.rs` - DHT operation context
* `veilid/recompression_manager.rs` - Migrate old-version compressed data
* `router/helpers.rs` - Route persistence (`route_update_config`, `persist_nav_order`, `current_path`)
* `veilid/pending_ops.rs` - Pending operations queue with BTreeSet indexes and dedup-on-enqueue
* `veilid/task_orchestrator.rs` - System state machine via watch channel
* `models/sync.rs` - Models derive `Reconcile` + `Hydrate` (autosurgeon) for conflict-free CRDT merging

# Security Architecture

## Peppers & Password Hashing

The application uses `OO_APP_PEPPER` — a secret value injected at build time via `option_env!("OO_APP_PEPPER")` — as a pepper for Argon2 password hashing.

* **Pepper**: Stored in `.env` file (not in source control)
* **Injection**: Compiled into binary via `dotenvx run -- cargo build`
* **Usage**: Combined with user's PIN for Argon2 PHC string hashing in `src/helpers/crypto/encryption.rs`

## Encryption & Compression

All data stored in Veilid undergoes:

1. **ZSTD Compression** (level 22) — `src/veilid/compression.rs`
2. **AEAD Encryption** — end-to-end encrypted with Veilid's crypto system
3. **Automerge CRDT** — for conflict-free sync across devices

## DHT Security Model

Identity records use DFLT(16) with subkey isolation:
- **Subkeys 0-2, 4**: Automerge CRDTs (profile, security, app state, pointers)
- **Subkey 3**: Already password-encrypted keypair blob
- **Subkeys 5-7**: Dictionary sync (metadata, chat dict blob, structured dict blob)
- **Subkeys 8-15**: Reserved for future use
- Each subkey is independently encrypted and compressed

# Project Structure

```
src/
├── main.rs                    # App entry, global signals (USER, PENDING_USER, NAV_BAR_ITEMS, LAST_ACTIVE_ROUTE, NETWORK_STATUS, CONVERSATION_META, WATCHED_CONVERSATIONS)
├── router/                    # Routing, navigation layout, routes
│   ├── mod.rs
│   ├── routes.rs              # AuthRoute, OnboardingRoute, Route
│   ├── nav_item.rs            # Navigation item definitions
│   ├── nav_layout.rs          # Navigation layout component
│   ├── account_layout.rs      # Account page layout
│   ├── helpers.rs             # Route persistence (route_update_config, persist_nav_order, current_path)
├── components/
│   ├── auth/                  # Login/signup, pairing
│   │   ├── login_signup.rs
│   │   ├── pairing.rs
│   │   ├── pin_gate.rs
│   │   └── mod.rs
│   ├── settings/              # Account, security, onboarding
│   │   ├── account.rs
│   │   ├── profile.rs
│   │   ├── security/
│   │   │   ├── biometric_toggle.rs
│   │   │   ├── password_change.rs
│   │   │   ├── pin_change.rs
│   │   │   └── mod.rs
│   │   └── mod.rs
│   ├── features/              # TOTP, AI, calendar, calls, chat
│   │   ├── totp.rs
│   │   ├── ai.rs
│   │   ├── calendar.rs
│   │   ├── calls.rs
│   │   ├── chat/
│   │   │   ├── chat_list.rs
│   │   │   ├── conversation_view.rs
│   │   │   ├── add_contact.rs
│   │   │   └── mod.rs
│   │   └── mod.rs
│   ├── shared/                # Reusable widgets
│   │   ├── shared_widgets.rs (CenteredPage, OrDividerLink)
│   │   ├── page_not_found.rs
│   │   ├── placeholder.rs
│   │   ├── glitch_text.rs
│   │   └── mod.rs
│   └── overlays/              # Modals, status indicators, toasts
│       ├── activity_line.rs
│       ├── error_toast.rs
│       ├── network_status_bar.rs
│       ├── post_register.rs
│       ├── sync_status.rs
│       └── mod.rs
├── helpers/
│   ├── crypto/                # Encryption, pairing, auth
│   │   ├── encryption.rs      # Pepper-based password hashing
│   │   ├── pairing.rs
│   │   ├── auth.rs
│   │   ├── biometric.rs
│   │   └── mod.rs
│   ├── platform/              # QR scanner, share, biometrics (platform-specific)
│   │   ├── qr.rs
│   │   ├── qr_scanner.rs
│   │   ├── share.rs
│   │   ├── deep_link.rs
│   │   └── mod.rs
│   ├── sync/                  # Store traits, sync status, automerge helpers
│   │   ├── store_trait.rs
│   │   ├── sync_status.rs
│   │   ├── upgrade_status.rs
│   │   ├── automerge.rs
│   │   └── mod.rs
│   ├── validation/            # Login/signup validation
│   │   ├── login_signup.rs
│   │   ├── post_register.rs
│   │   └── mod.rs
│   ├── async_utils.rs         # Cross-platform sleep, timeout, time helpers
│   ├── capnp.rs               # Generic pack/unpack for Cap'n Proto
│   ├── chat.rs                # Chat helper utilities (add contact flow)
│   ├── chat_hooks.rs          # Chat-related hooks (use_chat_store)
│   ├── hooks.rs               # General hooks (use_countdown)
│   ├── migration.rs           # Central migration registry for schema versioning
│   ├── network.rs             # Network status helpers
│   ├── totp.rs                # TOTP helper utilities
│   └── mod.rs
├── models/
│   ├── user/                  # User model submodules
│   │   ├── auth.rs
│   │   ├── store.rs
│   │   ├── sync.rs
│   │   ├── pairing.rs
│   │   ├── password.rs
│   │   ├── session_crypto.rs
│   │   ├── onboarding.rs
│   │   └── mod.rs
│   ├── chat/                  # Chat model submodules
│   │   ├── contact.rs         # ContactList, ChatContact (DhtSyncableChild)
│   │   ├── conversation.rs    # ConversationMeta, ConversationIndex
│   │   ├── message.rs         # ChatMessage, ChatMessageList
│   │   └── mod.rs
│   ├── app_state.rs           # App navigation state
│   ├── pending_operation.rs   # DHT sync operation model
│   ├── totp.rs                # TOTP token model and storage
│   ├── sync.rs                # Autosurgeon CRDT types (SyncPointers, ChildPointer)
│   └── mod.rs
├── veilid/                    # Veilid integration
│   ├── veilid_core.rs         # Initialization and lifecycle
│   ├── compression.rs         # Versioned zstd compression with trained dictionaries
│   ├── config.rs              # Platform-specific Veilid data directory
│   ├── dht_store.rs           # Generic DHT CRUD (compress + encrypt internally; encrypt-only variants for dictionary blobs)
│   ├── dht_sync.rs            # Identity-specific DHT sync with automerge
│   ├── dht_watcher.rs         # DHT ValueChange watcher
│   ├── dht_context.rs         # DHT operation context
│   ├── table_store.rs         # Local key-value storage
│   ├── startup.rs             # Pre-network initialization (compression + samples)
│   ├── sync_manager.rs        # Background sync orchestrator
│   ├── sync_queue.rs          # Sync queue with tokio::sync::Notify
│   ├── pending_ops.rs         # Pending operations queue
│   ├── task_orchestrator.rs   # System state machine
│   ├── dict_trainer.rs        # Background dictionary training task
│   ├── dict_sync.rs           # DHT dictionary synchronization
│   ├── training_queue.rs      # Pattern persistence with automerge
│   ├── pattern_extractor.rs   # N-gram, emoji, template extraction
│   ├── sample_collector.rs    # LRU cache for training samples
│   ├── recompression_manager.rs # Migrate old-version compressed data
│   └── mod.rs
├── schemas/                   # Cap'n Proto .capnp schema files
│   ├── user.capnp
│   ├── totp.capnp
│   ├── chat.capnp
│   ├── pending_operation.capnp
│   ├── app_state.capnp
│   └── learned_samples.capnp
└── bin/
    └── sample_generator.rs    # Generates binary training samples for dictionaries
```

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

## Dead Code Policy

When dead code is discovered during code review:

1. **Wire it up** — If the code provides utility (batch operations, optimizations), find places to use it
2. **Delete it** — If the code was added prematurely for optimization that isn't needed, remove it
3. **Never use `#[allow(dead_code)]`** — This hides the problem instead of solving it

**Rationale**: Dead code increases maintenance burden and cognitive load. Either use it or delete it.

## Non-Fatal Error Handling

For secondary operations that should not fail the primary flow, use explicit logging instead of silent `let _ =`:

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

Your project uses Dioxus from the git repository with specific features:

```toml
[dependencies]
dioxus = { git = "https://github.com/DioxusLabs/dioxus.git", features = [
    "router",
] }
manganis = { git = "https://github.com/DioxusLabs/dioxus.git" }

[features]
default = ["mobile"]
web = ["dioxus/web", "veilid-core/default-wasm"]
desktop = ["dioxus/desktop", "veilid-core/default-tokio"]
mobile = ["dioxus/mobile", "veilid-core/default-tokio"]
```

This project is client-side only. Do not introduce SSR/fullstack/server-function patterns unless explicitly requested.

# Dioxus Practices

Follow current Dioxus patterns used in docs and repo examples:

* Prefer `use_signal`, `use_memo`, `use_effect`, and `use_resource` for state and async data.
* Keep `#[component]` functions simple and use `?` in component bodies when falling through to an `ErrorBoundary`.
* Use `asset!` and `document::Stylesheet` for styles and static assets.
* Do not use removed APIs like `cx`, `Scope`, or `use_state`.
* For async data in this client-only app, prefer `use_resource` and browser/client APIs.

---

# Serialization with recapn (Cap'n Proto)

Reference: [recapn crate](https://crates.io/crates/recapn)

This project uses **recapn** (a Rust Cap'n Proto implementation) for binary serialization of models stored in Veilid's table store. Schemas are defined in `.capnp` files under `src/schemas/` and compiled to Rust at build time via `recapnc` in `build.rs`.

## Schema Location

* Schema files: `src/schemas/*.capnp`
* Generated code: included via `include!` from `OUT_DIR` in `src/models/mod.rs`

## Writing a Schema

```capnp
@0xdf8a2b851534999e;  # Unique file ID (generate with `capnp id`)

struct User {
    schemaVersion @0 :UInt32 = 1;
    username @1 :Text;
    keyPair @2 :EncryptedBlob;
    dhtKey  @3 :Text;
    dob     @4 :Int32;           # YYYYMMDD integer
    pinHash @5 :Text;            # Argon2 PHC string
    termsAccepted @6 :Bool;
    biometricsEnabled @7 :Bool;
    batchVersion @8 :UInt32 = 1; # Present in schema, not read during deserialization
    reservedBatch @9 :Data;      # Reserved for future batch metadata
}

struct EncryptedBlob {
    ciphertext @0 :Data;
    nonce      @1 :Data;
}

struct NavItemData {
    icon  @0 :Text;
    label @1 :Text;
    route @2 :Text;
}

struct AppState {
    navBarItems   @0 :List(NavItemData);
    lastActiveRoute @1 :Text;
}
```

## Serialization Pattern

Models use generic helper functions `pack` and `unpack` from `helpers/capnp.rs` for consistent serialization:

```rust
use crate::helpers::capnp::{pack, unpack};

fn to_packed_capnp(&self) -> Result<Vec<u8>> {
    pack::<user_capnp::User>(|mut root| {
        root.schema_version().set(USER_SCHEMA_VERSION);
        root.username().set_str(&self.username);
        let mut key_pair = root.key_pair().init();
        key_pair.ciphertext().set_slice(&self.keypair_encrypted);
        key_pair.nonce().set_slice(&self.nonce);
        root.dht_key().set_str(&self.dht_key);
        root.dob().set(self.dob);
        root.pin_hash().set_str(&self.pin_hash);
        root.terms_accepted().set(self.terms_accepted);
        root.biometrics_enabled().set(self.biometrics_enabled);
        root.batch_version().set(1);
        root.reserved_batch().set_slice(&[]);
    })
}

fn from_packed_capnp(bytes: &[u8]) -> Result<(Self, u32)> {
    unpack::<user_capnp::User, _>(bytes, |root| {
        let key_pair = root.key_pair().get();
        Ok((
            Self {
                username: root.username().get().as_str()?.into(),
                keypair_encrypted: Bytes::copy_from_slice(key_pair.ciphertext().get().as_slice()),
                nonce: Bytes::copy_from_slice(key_pair.nonce().get().as_slice()),
                dht_key: Arc::from(root.dht_key().get().as_str()?),
                dob: root.dob(),
                pin_hash: root.pin_hash().get().as_str()?.to_string(),
                terms_accepted: root.terms_accepted(),
                biometrics_enabled: root.biometrics_enabled(),
                keypair: None,
                sync_pointers: None,
            },
            root.schema_version(),
        ))
    })
}
```

## Guidance

* Define schemas in `src/schemas/` — `build.rs` compiles all `.capnp` files automatically.
* Use packed encoding (`write_message_packed` / `read_from_packed_stream`) for storage efficiency.
* Read text fields with `.get().as_str()?` and data fields with `.get().as_slice()`.
* Set text fields with `.set_str()` and data fields with `.set_slice()`.
* For lists, use `.init(len)` to allocate and `.at(idx).get()` to access builders.
* Keep serialization methods (`to_packed_capnp` / `from_packed_capnp`) as inherent methods on the model struct.
* Use the generic `pack`/`unpack` helpers in `helpers/capnp.rs` for consistency.

---

# Tailwind CSS (Current Best Practices)

Reference: [Tailwind CSS Documentation](https://tailwindcss.com)

Current Tailwind is CSS-first. Prefer configuring in CSS and avoid legacy `tailwind.config.js` unless migrating old code.

## Setup

```css
@import "tailwindcss";
@plugin "@tailwindcss/typography";
@plugin "daisyui" {
    themes:
        bumblebee --default,
        bumblebee --prefersdark;
}
@plugin "@iconify/tailwind4" {
    prefixes: "line-md", "heroicons";
    scale: 1.2;
}
@plugin "tailwindcss-motion";
@source "./src/**/*.{rs,html,css}";

@theme {
    --font-base: "IBM3270", ui-monospace, "Cascadia Code", "Source Code Pro", Menlo, Consolas, "DejaVu Sans Mono", monospace;
    --font-display: var(--font-base);
    --font-mono: var(--font-base);
    --font-sans: var(--font-base);
    --font-serif: var(--font-base);
}
```

## Guidance

* Use `@import "tailwindcss";` instead of legacy `@tailwind base/components/utilities` directives.
* Keep class names statically detectable. Do not build classes dynamically from partial strings.
* Use `@source`/`@source inline()` when classes come from external folders or generated strings.
* Prefer token-driven styling (`@theme`) over scattered arbitrary values when values are reused.
* Use the current important suffix syntax (e.g., `class="font-bold!"`) when important is needed.
* Leverage `@tailwindcss/typography` for rich text content with the `prose` class.
* Use `@iconify/tailwind4` for icon integration with classes like `icon-[line-md--alert-circle-twotone-loop]`.
* Apply `tailwindcss-motion` for advanced animations and transitions.

## Dioxus RSX Example

```rust
rsx! {
        div {
                class: "grid grid-cols-1 md:grid-cols-2 gap-4 p-6",
                div { class: "rounded-(--radius-card) bg-brand-500 text-white p-4", "Card" }
                div { class: "rounded-(--radius-card) bg-base-200 p-4", "Card" }
        }
}
```

---

# DaisyUI (Current Best Practices)

Reference: [DaisyUI Documentation](https://daisyui.com)

## Setup with Tailwind

```css
@import "tailwindcss";
@plugin "daisyui";

/* Optional plugin config */
@plugin "daisyui" {
        themes: light --default, dark --prefersdark;
        logs: false;
}
```

## Theme Customization

```css
@plugin "daisyui/theme" {
        name: "brand";
        default: true;

        --color-primary: oklch(0.6 0.24 265);
        --color-primary-content: oklch(0.98 0.01 260);
        --color-base-100: oklch(0.99 0.01 250);
}
```

## Guidance

* Configure DaisyUI via CSS `@plugin` blocks, not JS config.
* Switch themes via `data-theme`, not by toggling arbitrary class names.
* Prefer semantic DaisyUI tokens (`primary`, `base-*`, `info`, etc.) for consistency across themes.
* Prefer semantic radius utilities (`rounded-box`, `rounded-field`, `rounded-selector`) where appropriate.
* Avoid relying on `@apply` for DaisyUI modifier classes like `menu-active`; use component structure and theme tokens instead.
* Use the `prose` class (from `@tailwindcss/typography`) for text-heavy containers. Let `prose` handle heading sizes, spacing, and font weights — do not manually add `text-2xl`, `text-xl`, `font-bold`, etc. on headings inside `prose`.

## Dioxus RSX Example

```rust
rsx! {
        div { "data-theme": "brand", class: "p-6 space-y-4",
                button { class: "btn btn-secondary", "Primary" }
                input { class: "input input-bordered rounded-field w-full", placeholder: "Email" }
                div { class: "card bg-base-100 rounded-box shadow-sm",
                        div { class: "card-body",
                                h2 { class: "card-title", "Card" }
                                p { "Uses semantic theme tokens" }
                        }
                }
        }
}
```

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

* Identity stored as a DFLT(16) DHT record: subkeys 0–2 and 4 use automerge → zstd (level 22) → AEAD; subkey 3 stores the already-encrypted keypair blob (already password-encrypted, stored compressed).
* `dht_store.rs` — generic DHT CRUD (compress + encrypt internally; encrypt-only variants for dictionary blobs). `dht_sync.rs` — identity-specific layer with automerge.
* `sync.rs` models derive `Reconcile` + `Hydrate` (autosurgeon) for conflict-free CRDT merging.
* Background sync fires after local mutations (`update_onboarding`, `update_security`, `update_dob`).
* Pairing: existing device generates QR + 6-digit PIN → new device scans/pastes, enters PIN + password → `new_device_login` pulls from DHT.
* Native FFI follows the same pattern as biometric: `#[manganis::ffi]` + `spawn_blocking`. Plugins live in `native/apple/Sources/` and `native/android/`. Windows uses in-process `windows` crate APIs.
* Deep link scheme: `oo://pair?data=<base64url>` registered in Info.plist (`CFBundleURLTypes`).
* Error handling: bubble with `?`; use `.context()` only to convert `Option` → `Result`.

# Async Task Conventions

## Spawn Patterns

Two primary spawn patterns, designed for simplicity and safety:

| Pattern | Import | When to use |
|---------|--------|-------------|
| `spawn` | `use crate::helpers::spawn` | **The default**. Used for all async tasks, including those that access Dioxus signals. Safe on all platforms. |
| `spawn_blocking` | `use crate::helpers::spawn_blocking` | **CPU-bound tasks only**. Use for hashing, compression, or complex math. Offloads to background on native; runs inline on WASM. |

### Rules

- **`spawn`** — use for almost everything. It automatically uses the Dioxus runtime which is safe for `GlobalSignal` and component state.
- **`spawn_blocking`** — use ONLY for operations that would freeze the UI thread (Argon2, Zstd level 22). 
- **Prefer `spawn` over `tokio::spawn`** — our unified `spawn` abstraction prevents "outside of runtime" panics on native devices.
- On native targets, `tokio::spawn` should be avoided unless the task is pure async I/O and performance is absolutely critical, but even then, `spawn` is safer.

### Global Signals (require Dioxus runtime)

All of these are `GlobalSignal`s that **cannot** be accessed from `tokio::spawn`:

| Signal | File | Description |
|--------|------|-------------|
| `USER` | `main.rs` | Current authenticated user |
| `PENDING_USER` | `main.rs` | User awaiting PIN verification |
| `NAV_BAR_ITEMS` | `main.rs` | Reordered nav bar items |
| `LAST_ACTIVE_ROUTE` | `main.rs` | Last viewed route for restore |
| `NETWORK_STATUS` | `main.rs` | Veilid attachment state |
| `CONVERSATION_META` | `main.rs` | Latest ConversationMeta for watched conversations |
| `WATCHED_CONVERSATIONS` | `main.rs` | Vec of watched conversation keys (Mutex, requires Dioxus runtime) |
| `SYNC_STATUS` | `helpers/sync/sync_status.rs` | Pending sync count, in-progress flag |
| `SHOW_SYNC_MODAL` | `components/overlays/mod.rs` | Sync modal visibility |
| `UPGRADE_STATUS` | `helpers/sync/upgrade_status.rs` | Background upgrade/recompression progress |

# Logging

This project uses Dioxus's built-in logger which integrates with the `tracing` crate. The logger is automatically initialized by `dioxus::launch` and works across all platforms (Web, Desktop, Mobile).

## Usage

Import the logging macros from `dioxus::logger::tracing`:

```rust
use dioxus::logger::tracing::{info, warn, error};

// In development mode (debug level):
// Use debug! for detailed diagnostic information
dioxus::logger::tracing::debug!("Processing request: {:?}", request);

// In all modes (info level and above):
info!("User logged in successfully");
warn!("Retry attempt {} of {}", attempt, max);
error!("Failed to connect to DHT: {:?}", err);
```

## Log Levels

- `trace!` - Very detailed diagnostic information
- `debug!` - Debug information (dev mode only by default)
- `info!` - General informational messages
- `warn!` - Warning conditions
- `error!` - Error conditions

## Guidance

* **Never use `eprintln!` or `println!`** - Use Dioxus's tracing macros instead
* **Never import `tracing` crate directly** - Use `dioxus::logger::tracing::{info, warn, error}`
* Log levels are automatically configured: `DEBUG` in development, `INFO` in release
* On Web, logs go to browser console via `tracing-wasm`
* On Desktop/Mobile, logs use `tracing-subscriber`'s `FmtSubscriber`
* Android logs appear in logcat; iOS logs go to oslog

# Clone Avoidance Guidelines

## Prefer References Over Clones

**ALWAYS prefer references over cloning unless ownership transfer is required:**

1. **Function Parameters**: Use `&str` instead of `String`, `&[u8]` instead of `Vec<u8>`
2. **Struct Fields**: Use `Arc<str>` for frequently-cloned strings (usernames, IDs, keys)
3. **Closures**: Use `move` with `&T` instead of cloning before capture
4. **Collection Iteration**: Use `.iter()` with references, not `.into_iter()` with clones

## When Cloning is Appropriate

- Data must be sent across async boundaries (`spawn`, async tasks)
- `GlobalSignal` read guard cannot be held during async operations
- Creating owned values for serialization (Cap'n Proto pack)
- Veilid API requirements (`RecordKey`, `KeyPair` are not Clone-cheap)

## Anti-Patterns to Avoid

```rust
// BAD: Clone then clone again
let data = value.clone();
process(data.clone());

// GOOD: Clone once
process(value.clone());

// BAD: Clone for closure capture
let name = username.clone();
spawn(async move { use_name(name) });

// GOOD: Move the clone into closure
spawn(async move {
    let name = username.clone(); // If Arc<str>, this is free
    use_name(&name)
});
```

## Arc<str> for Shared Strings

Use `Arc<str>` for strings that are:

- Frequently cloned (usernames, identifiers, keys)
- Long-lived across the application
- Shared across multiple components

Avoid `Arc<str>` for:

- Short-lived temporary strings
- Strings that are modified after creation

# Migration Architecture

## Overview

All serialized data includes a version header enabling automatic migration:

```
[schema_version: 4 bytes (u32 LE)][payload]
```

## Adding New Schema Version

1. **Add field to Cap'n Proto schema** (new field number, never reuse):

```capnp
struct User {
    schemaVersion @0 :UInt32 = 1;
    username @1 :Text;
    // ... existing fields
    newField @8 :Text;  // NEW: next available number
}
```

2. **Bump CURRENT_VERSION** in model:

```rust
impl Migratable for User {
    const CURRENT_VERSION: u32 = 2;  // Was 1
    // ...
}
```

3. **Register migration** in `helpers/migration.rs`:

```rust
registry.register("User", 1, 2, |data| {
    let old = UserV1::from_packed_capnp(data)?;
    let new = UserV2 {
        schema_version: 2,
        username: old.username,
        new_field: compute_default(&old),
        // ...
    };
    new.to_packed_capnp()
});
```

## Migration Flow

```
Read Data
    │
    ▼
Extract Version
    │
    ├─ version == CURRENT → Return data as-is
    │
    └─ version < CURRENT
        │
        ▼
    Run Migration Chain: v1 → v2 → v3...
        │
        ▼
    Store Migrated Data
        │
        ▼
    Return Migrated (deprecated fields removed!)
```

## CRDT Migration (Automerge)

- **Adding fields**: Backward compatible (old clients ignore unknown fields)
- **Removing fields**: Use `#[serde(skip_serializing_if = "...")]` or migration
- **Type changes**: Require explicit migration

# Nightly Features

This project uses nightly Rust (1.96.0+). Required features:

```rust
#![feature(random)]           // std::random for randomness
#![feature(try_blocks)]       // try { } blocks for error handling
#![feature(let_chains)]       // if let ... && let ... chains
#![feature(slice_as_chunks)]  // Zero-copy chunking
#![feature(btree_extract_if)] // Efficient collection mutation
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
