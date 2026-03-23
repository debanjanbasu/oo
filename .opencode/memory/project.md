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

## Storage Architecture
- **Top-level identity**: DFLT(16) DHT record with subkeys
- **Subkey 4 (Registry)**: Automerge Map of `feature_id -> record_key` for infinite growth
- **Child records**: Resolve via `resolve_child_key_for::<T>()`

## Clone Avoidance
- `User.username` is `Arc<str>` — cheap clones (atomic increment)
- Use `username()` for `&str`, `username_arc()` for `Arc<str>`
- Prefer references over clones unless ownership transfer required
- `bytes::Bytes` required by Veilid API — cannot be removed

## Removed Dependencies (~180KB WASM savings)
- `rand` — replaced with Veilid's `random_bytes()`
- `url` — replaced with simple string parsing for `otpauth://`
- Single `getrandom = "0.3"` (matching automerge)

## Key Files
- `helpers/migration.rs` — Central migration registry for schema versioning
- `models/user/mod.rs` — User model with `Arc<str>` username
- `helpers/totp.rs` — Simple `otpauth://` parser (no `url` crate)
- `components/shared/glitch_text.rs` — Uses Veilid `random_bytes()`
