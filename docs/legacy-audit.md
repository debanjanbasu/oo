# Legacy Audit (Archive)

Last refreshed: 2026-04-10

The previous version of this document captured a greenfield cleanup plan for removing
legacy/backward-compatibility paths. Most items were executed during the refactor waves
and re-audits.

This file is intentionally kept short to avoid stale guidance.

## Current policy

1. No new backward-compatibility branches unless a real migration path exists.
2. Keep schema versions explicit and migration hooks intentional.
3. Prefer deleting dead compatibility code over carrying dormant fallback logic.

## Where to look now

- Active technical backlog: `docs/review-opportunities.md`
- Sync/runtime architecture: `docs/sync-pipeline.md`
- DHT model architecture: `docs/dht-architecture.md`
