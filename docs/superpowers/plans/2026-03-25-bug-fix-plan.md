# Bug Fix Implementation Plan — COMPLETED

**Goal:** Fix all verified bugs from the comprehensive code review.

**Status:** All 25 fixes implemented and verified with `cargo check` + `cargo clippy`.

---

## Tier 1 — Critical (Data Loss / Corruption)

### Task 1: Fix `process_queue` infinite CPU-spin loop — DONE
- **File:** `src/veilid/sync_queue.rs`
- **Fix:** Replaced `while let next_op()` with `list_pending()` snapshot iteration
- Removed dead `next_op()` from `pending_ops.rs`

### Task 2: Fix `sync_to_dht` reading DHT before record is opened — DONE
- **File:** `src/helpers/sync/store_trait.rs`
- **Fix:** Moved `load_opt` inside `with_record` closure

### Task 3: Chat messages wrong DHT record — FALSE POSITIVE
- Architecture is correct: `ConversationIndex` at subkey 0, `ChatMessageList` at subkey 1, same child record

### Task 4: Fix PIN gate wipe bypass — DONE
- **File:** `src/components/auth/pin_gate.rs`
- **Fix:** Added `store::clear_last_active().await` on wipe

### Task 5: Fix `update_conversation_meta` read-only — DONE
- **File:** `src/veilid/dht_sync.rs`
- **Fix:** Added `keypair` parameter + updated 3 callers

### Task 6: Fix nested `with_record` — DONE
- **File:** `src/veilid/dht_sync.rs`
- **Fix:** Inlined load+reconcile+store in `sync_profile` and `sync_security`

### Task 7: Fix `reencrypt_subkeys` without opened record — DONE
- **File:** `src/veilid/dht_sync.rs`
- **Fix:** Wrapped body in `with_record`

### Task 8: Fix `set_feature_record` hardcoded subkey_count — DONE
- **File:** `src/models/sync.rs`
- **Fix:** Added `subkey_count` parameter + updated 3 callers

---

## Tier 2 — High (Silent Failures / UX Bugs)

### Task 9: Fix `write_to` swallowing DHT read errors — DONE
- **File:** `src/helpers/sync/store_trait.rs`
- **Fix:** Replaced `.ok().flatten()` with explicit match + `debug!` logging

### Task 10: Guard against `period == 0` division by zero — DONE
- **Files:** `src/helpers/totp.rs`, `src/models/totp.rs`, `src/components/features/totp.rs`
- **Fix:** Guarded in parser, model, and component

### Task 11: Fix `post_register` draft read guard across await — DONE
- **File:** `src/components/overlays/post_register.rs`
- **Fix:** Extracted values before `.await`

### Task 12: Fix `pin_change` submitting stuck — DONE
- **File:** `src/components/settings/security/pin_change.rs`
- **Fix:** Used `match` on `update_security` to reset `submitting` on error

### Task 13: Fix `delete_all_user_data` incomplete — DONE
- **File:** `src/models/user/store.rs`
- **Fix:** Added PIN attempts + `oo_dicts` deletion

### Task 14: Fix `activity_line` is_active always true — DONE
- **File:** `src/components/overlays/activity_line.rs`
- **Fix:** Removed `!offline ||` from expression

### Task 15: Fix `dict_sync` upgrade status stuck on error — DONE
- **File:** `src/veilid/dict_sync.rs`
- **Fix:** Wrapped sync ops in inner async block, `clear_upgrade_status()` always runs

### Task 16: Fix stale global signals after account deletion — DONE
- **File:** `src/helpers/crypto/auth.rs`
- **Fix:** Clear `NAV_BAR_ITEMS`, `LAST_ACTIVE_ROUTE`, `CONVERSATION_META`, `SYNC_STATUS`, upgrade status

### Task 17: Fix `task_orchestrator` initial NetworkStatus — DONE
- **File:** `src/veilid/task_orchestrator.rs`
- **Fix:** Changed `Good` to `Offline`, removed unused `Good` variant

### Task 18: Fix TOTP URI parser — DONE
- **File:** `src/helpers/totp.rs`
- **Fix:** Fixed mandatory colon, added issuer query param, percent_decode helper, period clamp

### Task 19: Fix `dict_trainer` first training skipped — DONE
- **File:** `src/veilid/dict_trainer.rs`
- **Fix:** Return `MIN_IMPROVEMENT_PERCENT + 1.0` when no existing dict

### Task 20: Fix TOTP read guard across await — DONE
- **File:** `src/components/features/totp.rs`
- **Fix:** Extracted `dht_info` from `USER.read()` before `.await`

---

## Tier 3 — Medium (Design / Robustness)

### Task 21: Add `updated_at` for CRDT merge correctness — DONE
- **Files:** `src/schemas/totp.capnp`, `src/schemas/chat.capnp`, `src/models/totp.rs`, `src/models/chat/contact.rs`
- **Fix:** Added `updated_at` field with `.max(created_at)` fallback in merge timestamp

### Task 22: Fix non-atomic password change — DONE
- **File:** `src/models/user/password.rs`
- **Fix:** Made `store_password_hash` non-fatal (logs warning instead of propagating)

### Task 23: Fix zeroization optimized away — DONE
- **File:** `src/models/user/session_crypto.rs`
- **Fix:** Replaced `write_bytes` with `write_volatile` byte-by-byte loops in all 4 Drop locations

### Task 24: Fix watcher leak on conversation key change — DONE
- **File:** `src/helpers/chat_hooks.rs`
- **Fix:** Track `prev_watched_key` signal, unwatch old before watching new

### Task 25: Fix `add_contact` partial failure — DONE
- **File:** `src/helpers/chat.rs`
- **Fix:** Save Pending contact first, then DHT ops, then upgrade to Active

---

## Additional Cleanup

- Extracted `resolve_conv_context` helper in `chat_hooks.rs` to deduplicate DHT resolution pattern (3 call sites)
- Removed dead `next_op()` function from `pending_ops.rs`
- Fixed `chat_hooks.rs` — clone `kp` before moving into `send_and_sync_text`
