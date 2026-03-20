---
description: >-
  The project block: Stores durable, high-signal information about this codebase: commands, architecture notes,
  conventions, and gotchas.
label: project
limit: 5000
read_only: false
---
## Build & Verify Commands
- `dotenvx run -- ~/.cargo/bin/dx build --platform desktop` — full build with CSS generation
- `dotenvx run -- ~/.cargo/bin/dx serve` — dev server (should always be running)
- `cargo check` / `cargo clippy` — quick build verification (needs `assets/tailwind.css` to exist)
- `npx @tailwindcss/cli@4 -i tailwind.css -o assets/tailwind.css` — manual CSS generation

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

## Gotchas
- `tailwind.css` `@source inline()` must be single-line (multiline breaks Tailwind v4 parser)
- `asset!("/assets/tailwind.css")` fails if CSS not generated — run dx build or manual npx
- `CryptoKind.bytes()` returns `&[u8; 4]` (unchanged, not `Bytes`)
- `tokio::spawn` on native runs OUTSIDE the Dioxus runtime — accessing `USER`, `NETWORK_STATUS`, `SYNC_STATUS`, `PENDING_USER`, or any `GlobalSignal` from `tokio::spawn` panics with "Must be called from inside a Dioxus runtime." (crashed on iOS 2026-03-20)
