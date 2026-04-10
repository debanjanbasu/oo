# User Security Review (Current)

Last refreshed: 2026-04-10

This file supersedes the older long-form audit snapshot and reflects the current
post-refactor user architecture.

## Security invariants

1. User keypair material is stored encrypted at rest and decrypted only for active session use.
2. Password change updates local encrypted keypair first, then uses queued sync operations
   to propagate key and subkey re-encryption.
3. Session epoch invalidation is used to prevent stale async writes across auth transitions.
4. Queue retry/dead-letter behavior is the fallback path for network or DHT failures.

## Current high-priority follow-ups

1. Keep tightening typed error surfacing where silent fallback behavior still exists.
2. Continue auditing session-bound async paths for cancellation correctness.
3. Keep pair/share payload generation paths strict on validation and explicit error handling.

## Source of truth

For implementation details, prefer code plus:

- `docs/sync-pipeline.md`
- `docs/peer-signaling.md`
- `docs/dht-architecture.md`
