# Codebase Review Opportunities (Active)

Last refreshed: 2026-04-10

This file is the **active backlog only**. Completed work is tracked in git history and
checkpoint artifacts, not repeated here.

## High-value active opportunities

1. `src/chat/signal_dispatch.rs`
   - Fix typing-state consistency (`clear_typing_from_peer` branch inversion and mixed counter model).
2. `src/compression/codec.rs`
   - Remove version-check race by validating dictionary availability under one consistent registry read.
3. `src/sync/pending_ops.rs`
   - Extract transition helper to centralize index/dedup invariants.
4. `src/sync/queue.rs`
   - Split `process_queue` into smaller state-machine helpers and isolate retry/dead-letter transitions.
5. `src/compression/training_queue.rs`
   - Normalize key/column helpers and reduce repeated allocation-heavy aggregation paths.
6. `src/helpers/platform/share.rs`
   - Replace silent `Option`/length fallbacks with explicit error propagation for payload construction.
7. `src/chat/manager.rs`
   - Extract watch lifecycle helpers for open/watch and cancel/close paired operations.

## Scope notes

- Keep schema versioning and migration hooks explicit.
- Keep local-first durable writes as `local save -> enqueue -> background sync`.
- Treat direct network paths as control-plane exceptions only when they do not bypass durable state writes.
