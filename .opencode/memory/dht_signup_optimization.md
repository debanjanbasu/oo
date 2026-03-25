---
description: Code review bug fixes reference
label: dht_signup_optimization
limit: 5000
read_only: false
---
## Code Review Bug Fixes (2026-03-25)

25 bugs fixed across 24 files from comprehensive two-pass code review.

### Key Patterns Established
- **DHT record access**: Always use `with_record` before `load_opt`/`store`. Never nest `with_record` calls — inline the load+reconcile+store logic instead.
- **Signal read guards**: Never hold across `.await` — extract values first.
- **`write_to` vs inline**: `DhtSubkey::write_to` calls `with_record` internally — don't call it from inside another `with_record`.
- **Volatile zeroization**: Use `write_volatile` byte-by-byte, not `write_bytes` (dead store elimination).
- **Non-fatal secondary ops**: When a primary op succeeds (e.g., `store_user`), make secondary ops (e.g., `store_password_hash`) non-fatal to avoid inconsistent state.
- **DHT watcher cleanup**: Track previous key with `use_signal`, unwatch old before watching new in `use_effect`.
- **Partial failure safety**: Save local state first (Pending), then do remote ops, then upgrade to Active.
- **CRDT merge timestamps**: Use `updated_at.max(created_at)` to handle old data where `updated_at == 0`.

### Architecture Discoveries
- `resolve_child_key_for::<ConversationIndex>` returns the conversations child record (DFLT(4)) — `ConversationIndex` at subkey 0, `ChatMessageList` at subkey 1, same record.
- `NetworkStatus::Good` was dead code — removed entirely.
- `pending_ops::next_op()` peeks without removing — using in `while let` causes infinite loops.
- `resolve_conv_context` helper extracted in `chat_hooks.rs` to deduplicate DHT resolution across 3 call sites.
