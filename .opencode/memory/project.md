---
description: Updated project memory with compression architecture
label: project
limit: 5000
read_only: false
---
## Build & Verify Commands
- `dotenvx run -- ~/.cargo/bin/dx build --platform desktop` — full build with CSS
- `dotenvx run -- ~/.cargo/bin/dx serve` — dev server
- `cargo check` / `cargo clippy` — quick build verification
- `npx @tailwindcss/cli@4 -i tailwind.css -o assets/tailwind.css` — manual CSS
- Dictionary training: automatic via `dict_trainer::spawn()` in main.rs
- `cargo run --bin sample_generator` — generates binary training samples

## Veilid API (commit 9fee92be)
- `hash_password(Bytes, Bytes)` / `verify_password(Bytes, &str)` — takes `Bytes`
- `derive_shared_secret(Bytes, Bytes)` — takes `Bytes`
- `encrypt_aead(Bytes, ...) -> Bytes` / `decrypt_aead(Bytes, ...) -> Bytes`
- `Bytes::copy_from_slice()` for non-static borrows; `pepper.into()` for `&'static [u8]`
- `Bytes::from(owned_vec)` is zero-copy

## Spawn Conventions
- Component-scoped (use_effect, onclick): `spawn` from `dioxus::prelude::*`
- Dioxus signal access: `dioxus::prelude::spawn` — even in helpers/background tasks
- Pure I/O: `tokio::spawn` (hoisted import)
- CPU-bound FFI (QR, biometric): `tokio::task::spawn_blocking`
- **Never** use `tokio::spawn` for tasks touching Dioxus signals

## Compression (Versioned Dictionary-First)
- All runtime data: zstd level 22 + trained dictionaries
- Format: `[version: 8 bytes][compressed_data]`
- **Dictionary blobs use plain zstd** (`compress_plain`/`decompress_plain`) — no circular dependency
- Dictionaries stored in Veilid `TableDB` table `"oo_dicts"` — cross-platform, no `std::fs`
- Two-phase init: embedded `include_bytes!` at startup → async `reload_from_tablestore` after Veilid up
- Base samples embedded via `include_str!` — no fs dependency for retraining
- Background trainer works on ALL platforms (WASM, desktop, mobile)
- DHT dict sync uses `compress_plain`/`decompress_plain` — fresh devices can always decompress

## Chat Architecture
- **Contacts**: DFLT(1) child record, subkey 0 = `ContactList` automerge CRDT
- **Conversations index**: DFLT(4) child record, subkey 0 = `ConversationIndex`
- **Per-conversation**: DFLT(4) child record (meta, messages, remote pointer, group)
- **Dual-subkey**: each user writes own subkey 1, reads remote via pointer subkey 2
- **Routes**: `/chat` → ChatList, `/chat/:conversation_key` → ConversationView

## Gotchas
- `tailwind.css` `@source inline()` must be single-line (multiline breaks v4 parser)
- `CryptoKind.bytes()` returns `&[u8; 4]` (not `Bytes`)
- `tokio::spawn` on native runs OUTSIDE Dioxus runtime — accessing GlobalSignals panics
- `swap_both_dicts()`, `add_dict_version()`, `set_current_version()` are all async — use `.await`
- No `std::fs` anywhere in veilid module — all storage via `table_store` or embedded bytes
- Dict blobs in DHT use plain zstd — no chicken-and-egg problem on fresh devices
