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
- `random_bytes(usize) -> Bytes` — for randomness (replaces `rand` crate)

## Spawn & Signals
- **`spawn`** from `crate::helpers::spawn` — default; **`spawn_blocking`** — CPU-bound only
- **Avoid** `tokio::spawn` — unified `spawn` prevents "outside of runtime" panics
- Global signals: `USER`, `PENDING_USER`, `NAV_BAR_ITEMS`, `LAST_ACTIVE_ROUTE`, `NETWORK_STATUS`, `CONVERSATION_META`, `WATCHED_CONVERSATIONS` (Mutex), `SYNC_STATUS`, `SHOW_SYNC_MODAL`, `UPGRADE_STATUS`

## Storage Architecture
- DFLT(16) DHT record with subkeys 0-7 (8-15 reserved)
- Subkey 4 (Registry): Automerge Map of `feature_id -> record_key`
- Subkeys 5-7: dict sync (managed by `dict_sync.rs`)
- `store_encrypted`/`load_opt` (dict-compress+encrypt) vs `store_encrypted_no_dict`/`load_opt_no_dict` (encrypt only)
- Schema versioning via 4-byte header + `helpers/migration.rs`

## Clone Avoidance
- `User.username` and `User.dht_key` are `Arc<str>`
- `username()` → `&str`, `dht_key()` → `&str`, `dht_key_arc()` → `Arc<str>` (no `username_arc()` exists)

## Sync Queue Architecture (refactored)
- `SyncQueue` uses `OnceLock<Notify>` + `static IS_PROCESSING: AtomicBool`
- `SYNC_QUEUE`: `OnceCell<SyncQueue>` lazy init
- `ProcessingGuard` RAII: resets flag + `set_sync_in_progress(false)` + `refresh_sync_status()` on drop
- `start_background_processor` is standalone pub fn, `new()` is `const fn`

## Network Status (renamed)
- `Excellent` / `LocalOnly` (was `Poor`) / `Offline`

## Error Handling
- Non-fatal ops: `if let Err(e) = ... { warn!(...) }` instead of `let _ =`
- Some `let _ =` retained for true fire-and-forget cleanup

## Route Persistence
- `router/helpers.rs`: `route_update_config()`, `persist_nav_order()`, `current_path()`
- Auto-saves `LAST_ACTIVE_ROUTE` on navigation via `on_update` callback

## Build Config
- `overflow-checks = true` in release profile; VFE linker flags in `.cargo/config.toml`
- `getrandom = "0.3"` WASM-only (native gets it transitively via automerge)

## Key Files
- `helpers/hooks.rs` — `use_countdown` (simplified: 1s sleep when idle)
- `helpers/chat.rs`, `chat_hooks.rs` — chat utilities and hooks
- `router/helpers.rs` — route persistence (`route_update_config`, `persist_nav_order`, `current_path`)
- `veilid/compression.rs` — versioned zstd with trained dicts
- `veilid/dict_trainer.rs` — background training (1hr min interval, 1000 min samples)
- `veilid/dict_sync.rs` — DHT dictionary sync (subkeys 5-7)
- `veilid/sync_queue.rs` — drain-loop queue with `OnceLock`+`ProcessingGuard`

## Cap'n Proto (user.capnp)
- `schemaVersion @0`, `username @1`, `keyPair @2`, `dhtKey @3`, `dob @4`, `pinHash @5`, `termsAccepted @6`, `biometricsEnabled @7`
- Removed dead `batchVersion`/`reservedBatch` fields (were written but never read)

## Dead Code Policy
- Wire it up or delete it; never use `#[allow(dead_code)]`

## Recent Changes (2026-03-30)
- Splash screen: static "oo" → GlitchText hacker-decode animation
- Removed `tailwindcss-motion` plugin (unused); cleaned from pairing.rs, tailwind.css, package.json, AGENTS.md
- GlitchText re-exported from `components/mod.rs`
- QR scanner: WASM now uses real `getUserMedia` camera via `QrScannerOverlay` component (fullscreen overlay with live video + rqrr decode)
- Unified scanner UI: totp.rs, pairing.rs, add_contact.rs all use `QrScannerOverlay` with `show_scanner` signal pattern
- Cargo.toml: removed unused `Media_MediaProperties` Windows feature; added web-sys features for video (`HtmlVideoElement`, `MediaDevices`, `MediaStream`, `MediaStreamConstraints`, `MediaStreamTrack`)
- qr_scanner.rs: fixed Windows imports (added `BitmapPixelFormat`, `SoftwareBitmap`; removed dead `now_epoch_millis`, `MediaCaptureInitializationSettingsVideoDeviceId`), made `decode_rgba` pub(crate), fixed `can_scan()` on WASM to check `getUserMedia` availability

## Recent Changes (2026-03-29)
- Removed: `add_messages`, `add_entries` (premature optimization)
- Sync queue: Arc → static+OnceLock, ProcessingGuard RAII
- TOTP: `use_memo` for username caching
- `use_countdown`: simplified to 1s idle sleep (was 100ms polling)
- Error handling: systematic `let _ =` → `warn!` for non-fatal ops
- Route persistence via `router/helpers.rs`
