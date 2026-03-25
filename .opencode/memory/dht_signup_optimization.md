---
description: Code review bug fixes reference
label: dht_signup_optimization
limit: 5000
read_only: false
---
## Code Review Bug Fixes

### Round 1 (2026-03-25) — 45 bugs across 3 commits
Commits: `1e6fce9`, `7ce9ba7`, `b0971a8`

### Round 2 (2026-03-25) — 41 bugs across 6 batches (uncommitted)
- Batch 1: Veilid (13) — pending_ops race, recompression domain, dict double-compress, sync_queue secret encryption, compression fallback, dht_sync with_record, table_store TOCTOU, training_queue CRDT merge, sample_collector drain→snapshot, pattern_extractor ZWJ limit
- Batch 2: Models (5) — conversation dedup, contact single timestamp, message variable rename, totp timestamp+doc
- Batch 3: Helpers (9) — pairing key zeroing, store_trait merge_by_key >=→>, login_signup Unicode validation, hooks countdown CPU burn, chat early DHT key validation, share redundant clone, totp percent decoding, post_register DOB edge, encryption hoisted use
- Batch 4: Components (7) — pairing reactive login, pin_gate double-admit, add_contact QR off main thread, conversation_view onkeydown, glitch_text bytes formula, nav_layout route restoration+debounce
- Batch 5: Config (5) — main.rs sequential await (no tokio::try_join on WASM), Cargo.toml overflow-checks, .cargo/config.toml rustflags, Dioxus.toml wasm-opt features
- Batch 6: Refactor (1) — User.dht_key String→Arc<str> across 7 files

### Key Patterns Established
- DHT record access: Always use `with_record` before `load_opt`/`store`. Never nest calls.
- DHT record lifecycle: Close records after creation with `close_dht_record`.
- Signal read guards: Never hold across `.await`.
- `write_to` vs inline: `DhtSubkey::write_to` calls `with_record` internally.
- TOCTOU on signals: Guard write-back with freshness check or merge.
- Non-fatal secondary ops: When primary op succeeds, make secondary ops non-fatal.
- DHT watcher cleanup: Track previous key, unwatch old before watching new.
- Partial failure safety: Save local first, then remote, then upgrade status.
- CRDT merge timestamps: Use `updated_at.max(created_at)` for backward compat.
- percent_decode: Preserve consumed bytes on invalid hex sequences.
- Index-based removal: Use identity-based `retain` instead of positional `remove`.
- Shutdown: Use `tokio::spawn` on native (survives teardown), `spawn` on WASM.
- Dedup collections: Check before push to prevent duplicates.
- Security: Try inline operations before queueing secrets to persistent storage.
- merge_by_key: Use `>` not `>=` to prevent infinite sync loops.
- Encrypt old secrets before writing to pending ops queue.
