---
description: Updated project memory with chat architecture, dictionary compression, and DHT child records
label: project
limit: 5000
read_only: false
---
## Build & Verify Commands
- `dotenvx run -- ~/.cargo/bin/dx build --platform desktop` — full build with CSS generation
- `dotenvx run -- ~/.cargo/bin/dx serve` — dev server (should always be running)
- `cargo check` / `cargo clippy` — quick build verification (needs `assets/tailwind.css` to exist)
- `npx @tailwindcss/cli@4 -i tailwind.css -o assets/tailwind.css` — manual CSS generation
- Dictionary training: happens automatically via `dict_trainer::spawn()` in main.rs
- Dictionary sync: automatic via `dict_sync` when identity record changes
- Sample generation: `cargo run --bin sample_generator` — generates binary training samples

## Veilid API (commit 9fee92be) — Async Guard (`crypto!`)
- `hash_password(Bytes, Bytes)` / `verify_password(Bytes, &str)` — takes `Bytes`, not `&[u8]`
- `derive_shared_secret(Bytes, Bytes)` — takes `Bytes`
- `encrypt_aead(Bytes, ...) -> Bytes` / `decrypt_aead(Bytes, ...) -> Bytes` — preferred non-in-place
- `encrypt_in_place_aead(BytesMut, ...) -> BytesMut` — use only for decrypt→encrypt chains
- `.bytes()` on Nonce/PublicKey/SecretKey returns `Bytes` (not `&[u8]`)
- `Bytes::copy_from_slice()` for non-static borrows; `pepper.into()` for `&'static [u8]`
- `Bytes::from(owned_vec)` is zero-copy
- `veilid_core::bytes::{Bytes, BytesMut}` — re-exported, no direct dependency needed

## Veilid API — Sync Guard (`crypto_system!`)
- `encrypt_aead(&[u8], ...) -> Vec<u8>` / `decrypt_aead(&[u8], ...) -> Vec<u8>` — unchanged
- `derive_shared_secret(&[u8], &[u8])` — unchanged
- `encrypt_in_place_aead(&mut dyn CryptoSystemBuffer, ...)` — Vec<u8> implements the trait

## Spawn Conventions
- Component-scoped (use_effect, onclick): `spawn` from `dioxus::prelude::*`
- Dioxus signal access (USER, NETWORK_STATUS, etc.): `dioxus::prelude::spawn` — even in helpers/background tasks
- Pure I/O (directory entry, table-store persist): `tokio::spawn` (hoisted import)
- CPU-bound FFI (QR, biometric): `tokio::task::spawn_blocking`
- **Never** use `tokio::spawn` for tasks touching Dioxus signals — panics with "Must be called from inside a Dioxus runtime."

## Compression (Versioned Dictionary-First)
- All compression uses zstd level 22 + trained dictionaries — NO plain zstd fallback
- Data format: `[version: 8 bytes][compressed_data]` — enables backward compatibility
- `compression::compress(data, CompressionDomain::Chat|Structured)` — prepends version header
- `compression::decompress(data, domain)` — reads version, uses correct dictionary
- Dictionaries trained at runtime from user data via `dict_trainer` background task
- Multiple dictionary versions kept in memory for backward compatibility
- Cross-device sync via DHT: `dict_sync` module handles version synchronization
- Chat partners share dictionaries through identity record

## Chat Architecture
- **Contacts**: DFLT(1) child record, subkey 0 = automerge CRDT `ContactList`
- **Conversations index**: DFLT(4) child record, subkey 0 = automerge CRDT `ConversationIndex`
- **Per-conversation**: DFLT(4) child record
  - Subkey 0: `ConversationMeta` (automerge CRDT)
  - Subkey 1: `ChatMessageList` local messages (automerge CRDT)
  - Subkey 2: `RemotePointer` — points to other user's conversation record
  - Subkey 3: `GroupMembership` (automerge CRDT)
- **Dual-subkey**: each user writes to own subkey 1, reads remote via pointer in subkey 2
- **Contact discovery**: QR with `username|dht_key` format, deep link `oo://chat?dht=<key>&user=<name>`
- **Routes**: `/chat` → ChatList, `/chat/:conversation_key` → ConversationView
- **DaisyUI**: `chat chat-start`/`chat-end`, `chat-bubble-primary`/`chat-bubble-secondary`

## Gotchas
- `tailwind.css` `@source inline()` must be single-line (multiline breaks Tailwind v4 parser)
- `asset!("/assets/tailwind.css")` fails if CSS not generated — run dx build or manual npx
- `CryptoKind.bytes()` returns `&[u8; 4]` (unchanged, not `Bytes`)
- `tokio::spawn` on native runs OUTSIDE the Dioxus runtime — accessing `USER`, `NETWORK_STATUS`, `SYNC_STATUS`, `PENDING_USER`, or any `GlobalSignal` from `tokio::spawn` panics with "Must be called from inside a Dioxus runtime." (crashed on iOS 2026-03-20)
- `LazyLock` for dictionary loading (not `OnceLock`) — dictionaries loaded once at first use

## Dictionary Sync (Now Fully Wired)
- **Training → DHT publish**: `dict_trainer::publish_dict_to_dht()` called after `swap_both_dicts()`
- **DHT watcher → dict sync**: `dict_sync::check_and_sync()` called after identity sync
- **Decompression → version tracking**: `recompression_manager::track_version()` called in `dht_store::load_opt/load_chat` and `table_store::load_opt`
- **Recompression**: `recompression_manager::recompress_table_store()` iterates all table keys, checks version headers, recompresses old data
