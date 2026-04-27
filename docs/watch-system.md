# DHT Watch System — Architecture

## Overview

The watch system subscribes to Veilid DHT `ValueChange` notifications for conversation SMPL records so open conversations can merge remote changes without polling. A single watch still covers the whole SMPL record, but local processing is now split into two bounded stages:

1. **Update ingress** — `ValueChangeIngress` struct (`veilid/core/updates_value_change.rs`) coalesces dirty keys via `CoalescedState`, marks forced-resync when Veilid reports `count == 0` / empty subkeys, triages local vs non-local keys (forwarding the latter to the change dispatcher), and dispatches with bounded concurrency via a `Semaphore(MAX_CONCURRENT_HANDLERS = 4)`.
2. **Change dispatcher** — `DirtyChangeDispatcher` struct (`veilid/change_dispatcher.rs`) coalesces deferred keys behind a second bounded `CoalescedState` (capacity `CHANNEL_CAPACITY = 256`). When that map saturates, it does **not** drop events; it schedules one forced resync sweep across locally known conversations. Also dispatches with bounded concurrency via `Semaphore(MAX_CONCURRENT_HANDLERS = 4)`.

The result is eventual recovery without blocking Veilid callback threads or introducing unbounded buffers.

## Tracking State

`CONV_MANAGER` (`main.rs`) owns a process-local `ConversationManager`:

| Field | Type | Purpose |
|---|---|---|
| `active` | `HashMap<Arc<str>, WatchState>` | Per-conversation watch lifecycle state (`Opening`, `Open`, `Closing`) |

`chat/hooks.rs` drives `watch_conversation_if_current()` / `unwatch_conversation_if_current()` with a captured `SessionGuard` plus per-conversation generation invalidation, so rapid conversation switching cannot let stale async tasks reopen a watch that was already replaced.

## SMPL Coverage

A conversation watch always targets the full SMPL record (`watch_dht_values(key, None)`):

- `0` — `ConversationManifest`
- `1` — `ConversationRoster`
- `2` — `ConversationKeyRing`
- `3 + (member * 2)` — `ParticipantFeedMeta`
- `3 + (member * 2) + 1` — member head `MessagePage`

Archive pages live in chained DFLT records, so the live watch only sees the archive pointer metadata (`ParticipantFeedMeta`). Archive bodies are backfilled lazily.

## Conversation Change Handling

`chat/watcher.rs::handle_conversation_change()` now handles all conversation-relevant subkeys incrementally:

| Change | Live action |
|---|---|
| Manifest | Reload only manifest and save locally |
| Roster | Reload roster (and manifest only if requested), save locally |
| Key ring | Reload key ring and save locally |
| Feed meta | Reload only that member’s `ParticipantFeedMeta`, update `my_feed_meta` when the slot is ours, and decide whether archive backfill is needed |
| Head page | Reload only the touched member page and merge messages locally |

### Sender validation during page merge

Remote pages are trusted by **roster slot identity**, not by `sender_username` text inside each message:

- the changed subkey determines the member slot
- the roster entry for that slot provides the authoritative `identity_key`
- legacy dedup fallback uses `seq + identity_key`
- incoming `sender_username` is normalized to the roster member before merge

This prevents username/display-field spoofing from affecting watcher merges.

### Lazy archive backfill

A feed-meta refresh does **not** immediately load archive chains on every change. Instead, the watcher checks whether local messages show a gap relative to `head_page_start_seq` / `archive_key`. Only then does it spawn a background `load_archive_chain()` for that member and merge the recovered pages.

Cold hydration and archive backfill now share one bounded semaphore budget per hydration run. Member head-page pulls fan out under that shared budget, archive-chain loads do the same for per-member backfill, and results are merged back in deterministic member order before the final local-message sort.

### Head-first cold open

Opening a conversation from a cold local cache now uses `hydrate_conversation_heads()` first:

1. load key ring / manifest / roster / current head pages
2. save head state locally so the conversation can render immediately
3. start archive-chain backfill in a background task
4. touch `CONVERSATION_META.last_feed_update` when backfill lands so the open timeline reloads automatically

The conversation UI shows inline loading state while head hydration is in flight and a separate “loading older messages” state while archive backfill continues.

## Overflow Recovery

If the secondary dispatcher’s dirty-key map reaches `config::dispatcher::CHANNEL_CAPACITY`, it sets one overflow flag and later runs a bounded recovery sweep:

1. load local `ConversationIndex`
2. iterate known conversations
3. call `handle_conversation_change()` with the full local subkey range for each conversation

No callback blocking, no dropped overflow event queue, and no unbounded key accumulation.

## Session Currency Rules

The watch path re-checks session currency after awaited DHT work and before local-store / signal writes:

- watcher owner/member updates
- invite acceptance DHT pulls
- cold hydration saves
- watch start/stop orchestration

`cancel_all_watches()` still performs explicit logout cleanup, but stale UI lifecycle work is filtered through `SessionGuard`.

## Direct Peer Signaling Integration

`PeerSignal::NewData` remains the low-latency accelerator for member feed pulls, but it is now sender-proved before use:

- signal carries the sender's claimed identity plus a signature proof from the sender's identity-record keypair
- dispatch derives sender identity from that proof before roster checks and requires it to match the on-wire sender identity
- `member_subkey` must match the sender’s roster slot
- only then does it trigger a targeted `handle_conversation_change()` pull

DHT watches remain the durable fallback when `app_message` delivery is missed.

## Key Files

| File | Responsibility |
|---|---|
| `src/chat/manager.rs` | Stateful watch lifecycle (`Opening/Open/Closing`) + session-guarded UI watch wrappers |
| `src/chat/hooks.rs` | Hook-side watch start/stop orchestration with captured `SessionGuard` + generation invalidation for rapid key switches |
| `src/chat/watcher.rs` | Incremental manifest/roster/key-ring/feed-meta/page pulls, sender validation, lazy archive backfill, `CONVERSATION_META` feed-update touch |
| `src/chat/watcher_updates.rs` | Sub-module: owner subkey change handlers (manifest, roster, key-ring updates) |
| `src/chat/watcher_member.rs` | Sub-module: member feed-meta and head-page change handlers, archive backfill triggers |
| `src/chat/record/hydration.rs` | Single-open head hydration, reusable background archive backfill, shared-budget archive loading, malformed-key progress handling |
| `src/veilid/core/updates_value_change.rs` | `ValueChangeIngress` struct: primary dirty-key coalescer + bounded semaphore-based supervisor dispatch for local watched keys |
| `src/veilid/change_dispatcher.rs` | `DirtyChangeDispatcher` struct: secondary bounded dirty-key coalescer + overflow-triggered conversation resync sweep |
| `src/veilid/coalesced_queue.rs` | `CoalescedState` / `CoalescedJob` — shared coalescing primitive used by both stages |
