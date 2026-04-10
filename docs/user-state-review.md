# User State Review (Current)

Last refreshed: 2026-04-10

This file replaces the pre-refactor audit that referenced the old `src/models/user/*`
layout. The user domain is now centered in `src/user/*` with explicit bridges into
identity/sync infrastructure.

## Current structure

- `src/user/*` owns auth, onboarding, password, pairing, local user storage, and user watchers.
- `src/identity/*` owns identity-record sync context and DHT-facing identity operations.
- `src/helpers/session.rs` owns session epoch invalidation and scoped cancellation primitives.

## Current state

1. User codec and store paths are separated (`src/user/codec.rs`, `src/user/store.rs`).
2. Schema-version boundaries are explicit at encode/decode surfaces.
3. Durable syncable state follows local-first persistence + queued background sync.

## Remaining opportunities

1. Keep tightening session-guard usage in long-lived async user/chat flows.
2. Reduce repeated account-scoped storage key composition via shared helpers.
3. Keep user docs aligned with `docs/dht-architecture.md` and `docs/sync-pipeline.md`.

## Source of truth

For synchronization and persistence details, prefer:

- `docs/sync-pipeline.md`
- `docs/dht-architecture.md`
