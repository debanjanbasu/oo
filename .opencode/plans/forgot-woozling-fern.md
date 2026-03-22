# Plan: Fix AGENTS.md and Memory Blocks

## Context

AGENTS.md and memory blocks have drifted from the actual codebase after significant changes (chat system, dictionary compression, child record architecture). This plan corrects all discrepancies.

---

## 1. AGENTS.md — Update Project Structure (lines 101-204)

**Changes:**
- `features/chat.rs` → `features/chat/` directory with 4 files
- Add 7 missing `src/veilid/` modules: `dict_trainer.rs`, `dict_sync.rs`, `training_queue.rs`, `pattern_extractor.rs`, `sample_collector.rs`, `recompression_manager.rs`, `dht_context.rs`
- Add `src/models/chat/` directory (4 files)
- Add `src/schemas/chat.capnp`, `learned_samples.capnp`
- Add `src/bin/sample_generator.rs`
- `helpers/sync/timing.rs` → remove (doesn't exist), rename description to "Store traits, sync status, automerge helpers"

## 2. AGENTS.md — Fix DHT Record Structure (line 51)

**Change:**
```
- * **Subkeys 5–15**: Reserved for future inline data
+ * **Subkey 5**: Dictionary metadata (automerge CRDT with dict_version)
+ * **Subkey 6**: Chat dictionary blob (compressed zstd)
+ * **Subkey 7**: Structured dictionary blob (compressed zstd)
+ * **Subkeys 8–15**: Reserved for future use
```

## 3. Memory Block `project` — Fix file paths

- Change `src/helpers/dict_trainer.rs` → `src/veilid/dict_trainer.rs` (and all 6 dict-related files)
- Update compression description to mention versioned dictionaries

## 4. Memory Block `dht_signup_optimization` — Fix file paths

- Fix references to dict modules from `src/helpers/` to `src/veilid/`

## 5. Memory Block `pairing_timer_fix` — Clear stale content

- Clear value to `(empty — archived)` — content is a duplicate of Page Text Sizing Convention already in AGENTS.md

## 6. Memory Block `timer_usage_guidelines` — Fix sleep_ms location

- `helpers/sync/timing.rs` → `helpers/async_utils.rs` (timing.rs doesn't exist)

## 7. Memory Block `totp_timer_fix` — Confirm empty

- Already empty, no change needed

---

## Verification

After edits:
- `grep -r "helpers/dict_trainer" src/` should return nothing (paths are in `veilid/`)
- `grep -r "helpers/sync/timing" src/` should return nothing (file doesn't exist)
- Project structure tree should match actual `ls -R src/` output
- Memory blocks should have correct file paths

## Scope

- File edits only (no new code, no deletions)
- AGENTS.md + 4 memory blocks
- No functional code changes
