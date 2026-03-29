---
description: Key patterns from code review rounds (internalized)
label: dht_signup_optimization
limit: 5000
read_only: false
---
## Established Patterns (from code review rounds 1-2, fully internalized)

- DHT record access: Always use `with_record` before `load_opt`/`store`. Never nest calls.
- DHT record lifecycle: Close records after creation with `close_dht_record`.
- Signal read guards: Never hold across `.await`.
- TOCTOU on signals: Guard write-back with freshness check or merge.
- Non-fatal secondary ops: When primary op succeeds, make secondary ops non-fatal.
- DHT watcher cleanup: Track previous key, unwatch old before watching new.
- Partial failure safety: Save local first, then remote, then upgrade status.
- Security: Try inline operations before queueing secrets to persistent storage.
- merge_by_key: Use `>` not `>=` to prevent infinite sync loops.
- Encrypt old secrets before writing to pending ops queue.
- Shutdown: Direct await `veilid_shutdown()` — no special spawn needed.
- Dedup collections: Check before push to prevent duplicates.
