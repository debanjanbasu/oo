---
description: Project architecture and conventions
label: project
limit: 5000
read_only: false
---
## Build & Verify Commands
- `dotenvx run -- ~/.cargo/bin/dx build --platform desktop` — full build with CSS
- `dotenvx run -- ~/.cargo/bin/dx serve` — dev server
- `cargo check` / `cargo clippy` — quick build verification
- `npx @tailwindcss/cli@4 -i tailwind.css -o assets/tailwind.css` — manual CSS

## Rust Toolchain
- **Nightly required** (1.96.0+) for `#![feature(random, try_blocks, let_chains, slice_as_chunks, btree_extract_if)]`

## Veilid API (commit 9fee92be)
- `hash_password(Bytes, Bytes)` / `verify_password(Bytes, &str)` — takes `Bytes`
- `derive_shared_secret(Bytes, Bytes)` — takes `Bytes`
- `encrypt_aead(Bytes, ...) -> Bytes` / `decrypt_aead(Bytes, ...) -> Bytes`
- `Bytes::copy_from_slice()` for non-static borrows; `pepper.into()` for `&'static [u8]`
- `Bytes::from(owned_vec)` is zero-copy
- `random_bytes(usize) -> Bytes` — for randomness (replaces `rand` crate)

## Spawn Conventions
- **`spawn`** from `crate::helpers::spawn` — default for all async tasks
- **`spawn_blocking`** — CPU-bound tasks only (Argon2, Zstd level 22)
- **Avoid** `tokio::spawn` — use unified `spawn` abstraction

## Global Signals (require Dioxus runtime)
| Signal | File | Description |
|--------|------|-------------|
| `USER` | `main.rs` | Current authenticated user |
| `PENDING_USER` | `main.rs` | User awaiting PIN verification |
| `NAV_BAR_ITEMS` | `main.rs` | Reordered nav bar items |
| `LAST_ACTIVE_ROUTE` | `main.rs` | Last viewed route for restore |
| `NETWORK_STATUS` | `main.rs` | Veilid attachment state |
| `CONVERSATION_META` | `main.rs` | Latest ConversationMeta for watched conversations |
| `SYNC_STATUS` | `helpers/sync/sync_status.rs` | Pending sync count, in-progress flag |
| `SHOW_SYNC_MODAL` | `components/overlays/mod.rs` | Sync modal visibility |
| `UPGRADE_STATUS` | `helpers/sync/upgrade_status.rs` | Background upgrade/recompression progress |

## Storage Architecture
- **Top-level identity**: DFLT(16) DHT record with subkeys 0-7 (8-15 reserved)
- **Subkey 4 (Registry)**: Automerge Map of `feature_id -> record_key` for infinite growth
- **Child records**: Resolve via `resolve_child_key_for::<T>()`
- **Schema versioning**: All serialized data includes a 4-byte version header; migrations run automatically via `helpers/migration.rs`

## Clone Avoidance
- `User.username` and `User.dht_key` are `Arc<str>` — cheap clones (atomic increment)
- Use `username()` / `dht_key()` for `&str`, `username_arc()` / `dht_key_arc()` for `Arc<str>`
- Prefer references over clones unless ownership transfer required
- `bytes::Bytes` required by Veilid API — cannot be removed

## DHT Store Variants
- `store_encrypted` / `load_opt` — standard path: dict-compress + encrypt
- `store_encrypted_no_dict` / `load_opt_no_dict` — encrypt only (for dictionary blobs that must not be dict-compressed)

## Build Config
- `overflow-checks = true` in release profile (Cargo.toml)
- Rustflags in `.cargo/config.toml` (VFE linker flags)
- `wasm-opt` uses specific features instead of `--all-features`

## Removed Dependencies (~180KB WASM savings)
- `rand` — replaced with Veilid's `random_bytes()`
- `url` — replaced with simple string parsing for `otpauth://`
- Single `getrandom = "0.3"` (matching automerge)

## Key Files
- `helpers/migration.rs` — Central migration registry for schema versioning
- `helpers/hooks.rs` — Reusable hooks (`use_countdown`)
- `helpers/chat.rs` — Chat helper utilities (add contact flow)
- `helpers/chat_hooks.rs` — Chat-related hooks (`use_chat_store`)
- `models/user/mod.rs` — User model with `Arc<str>` username
- `helpers/totp.rs` — Simple `otpauth://` parser (no `url` crate)
- `components/shared/glitch_text.rs` — Uses Veilid `random_bytes()`
- `veilid/compression.rs` — Versioned zstd compression with trained dictionaries
- `veilid/recompression_manager.rs` — Migrate old-version compressed data

## Automerge 0.8.0 Enhancements (Added)
- **batch_create_object**: Added batchVersion and reservedBatch fields to User Cap'n Proto schema for efficient creation of complex nested automerge objects
- **init_root_from_hydrate**: Optimized identity record initialization in `dht_sync.rs` using `AutoCommit::init_root_from_hydrate()` for better performance when setting up complex initial states
- **Improved splice**: Added batch addition methods (`add_messages`, `add_entries`) to ChatMessageList and ConversationIndex for efficient batch operations
- **Performance benchmarks**: Added benchmarks in `benches/automerge_benchmarks.rs` to measure performance improvements

## Dead Code Policy
- Wire it up if useful, or delete if premature optimization
- Never use `#[allow(dead_code)]`

## Optimization Review (2026-03-29)
- Cargo.toml: `zdict_builder` to native zstd, `unstable` to png, `anyhow` added
- compression.rs: Pre-allocate Vec capacity
- Removed: `add_messages`, `add_entries` (premature optimization)
- Fixed: redundant clones, const fn, doc issues
