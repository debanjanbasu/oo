# DHT Watch System — Architecture

## Overview

The watch system subscribes to Veilid DHT `ValueChange` notifications for conversation records, enabling real-time message delivery and roster updates without polling. It uses an **O(N+M)** strategy: N manifest watches (always active) + M feed watches (active conversation only).

## Tracking State

Two process-level `Mutex`-guarded collections track active watches:

| Collection | Type | Contents |
|---|---|---|
| `WATCHED_CONVERSATIONS` | `HashSet<String>` | Manifest record keys for all joined conversations |
| `ACTIVE_FEED_WATCHES` | `HashMap<String, String>` | `feed_key → manifest_key` for the currently viewed conversation |

## Data Flow

```
┌─────────────────────────────────────────────────────────────────────┐
│                        Veilid Network                               │
└────────────────────────────┬────────────────────────────────────────┘
                             │ VeilidUpdate::ValueChange
                             ▼
┌─────────────────────────────────────────────────────────────────────┐
│  updates.rs :: process_updates()                                    │
│                                                                     │
│  1. If count == 0 && key is watched → spawn renew_watch()           │
│  2. Forward change to change_dispatcher::enqueue()                  │
└────────────────────────────┬────────────────────────────────────────┘
                             │ mpsc channel (capacity 256)
                             ▼
┌─────────────────────────────────────────────────────────────────────┐
│  change_dispatcher.rs :: Coalescing Dispatcher                      │
│                                                                     │
│  ┌──────────────────────────────────────────────────────────┐       │
│  │  HashMap<key, Option<VeilidValueChange>>                 │       │
│  │                                                          │       │
│  │  • Key in-flight? → replace pending with latest change   │       │
│  │  • Key idle?      → spawn handler immediately            │       │
│  │  • Handler done   → check pending, spawn if exists       │       │
│  └──────────────────────────────────────────────────────────┘       │
│                                                                     │
│  Semaphore(4) — max 4 concurrent handlers                           │
└────────────────────────────┬────────────────────────────────────────┘
                             │ dht_watcher::handle_dht_change()
                             ▼
┌─────────────────────────────────────────────────────────────────────┐
│  identity_watcher.rs :: handle_dht_change()                         │
│                                                                     │
│  Dispatch by key lookup:                                            │
│                                                                     │
│  ┌─ key in WATCHED_CONVERSATIONS ──► handle_manifest_change()       │
│  │                                                                  │
│  ├─ key in ACTIVE_FEED_WATCHES ────► handle_feed_change()           │
│  │                                                                  │
│  └─ key == user's identity record ─► pull identity/child changes    │
└─────────────────────────────────────────────────────────────────────┘
```

## Watch Lifecycle

### State Transitions

```
                  watch_conversation(key)
                         │
                         ▼
              ┌─────────────────────┐
              │   WATCHING          │◄─── renew_watch() (count == 0)
              │                     │◄─── reestablish_watches() (reattach)
              │  • manifest: sk 0-1 │
              │  • feeds: sk 0      │
              └──────────┬──────────┘
                         │
            ┌────────────┼────────────┐
            ▼            ▼            ▼
   unwatch_conversation  logout    network detach
            │            │            │
            ▼            ▼            ▼
        ┌────────┐  ┌──────────┐  ┌───────────────┐
        │UNWATCHED│  │CANCELLED │  │WATCHES DROPPED│
        │(single) │  │(all)     │  │(by Veilid)    │
        └────────┘  └──────────┘  └───────┬───────┘
                                          │ reattach
                                          ▼
                                   reestablish_watches()
                                   (back to WATCHING)
```

### Starting Watches — `watch_conversation(key)`

```
1. Lock WATCHED_CONVERSATIONS
   └─ Insert key (skip if already present → idempotent)

2. Open DHT record (read-only, no keypair)

3. watch_dht_values(key, subkeys 0-1)    ← manifest + roster
   └─ On failure: remove from set, close record

4. Load local roster for this conversation
   └─ For each active member (except own feed):
      └─ watch_feed(ctx, member.feed_key, manifest_key)

5. watch_feed():
   ├─ Open DHT record (read-only)
   ├─ watch_dht_values(feed_key, subkey 0)
   └─ Insert into ACTIVE_FEED_WATCHES: feed_key → manifest_key
```

### Receiving Changes — `process_updates()`

The Veilid update callback (`update_callback`) forwards events through a buffered `mpsc` channel (capacity 100) to `process_updates()`, which runs in a dedicated task.

For `VeilidUpdate::ValueChange`:

1. **Watch renewal check**: If `change.count == 0` and the key is in either tracking set → spawn `renew_watch()` (the watch expired, re-issue it)
2. **Dispatch**: Forward to `change_dispatcher::enqueue()` unconditionally

### Change Dispatcher — Coalescing + Concurrency Limiting

The dispatcher prevents unbounded task fan-out from rapid DHT changes:

| Parameter | Value |
|---|---|
| Channel capacity | 256 |
| Max concurrent handlers | 4 (Semaphore) |
| Coalescing | Per-key: latest change replaces pending |

**Algorithm:**

```
receive(change):
  key = change.key.to_string()
  if key already in HashMap:
    replace pending value with this change    ← coalescing
  else:
    insert key with None, spawn handler       ← immediate dispatch

handler_done(key):
  if pending[key] is Some(next_change):
    take it, spawn new handler                ← drain pending
  else:
    remove key from HashMap                   ← idle
```

This ensures at most one handler per key runs at a time, and rapid successive changes for the same key are collapsed to only the latest.

### Dispatch — `handle_dht_change()`

Three-way branch based on key membership:

| Key location | Handler | Action |
|---|---|---|
| `WATCHED_CONVERSATIONS` | `handle_manifest_change()` | Roster diff, new member feed pulls |
| `ACTIVE_FEED_WATCHES` | `handle_feed_change()` | Message merge, preview update |
| User's own identity key | Identity pull | Profile/security/child record sync |

### Feed Change Handling — `handle_feed_change()`

```
1. Session epoch guard (discard if session changed)
2. Load feed meta + head page from DHT
3. Load local page (or create empty)
4. Merge messages by seq number into local page
5. Save merged page locally
6. Update ConversationIndex preview:
   ├─ last_message_at, last_message_preview (first 50 chars)
   ├─ Increment unread_count for messages after old last_message_at
   └─ Re-sort conversations by last_message_at (descending)
```

### Manifest Change Handling — `handle_manifest_change()`

```
1. Short-circuit: only process if roster subkey (1) changed
2. Load old roster locally (for diffing)
3. Load new roster from DHT → save locally
4. Diff: collect old feed keys, iterate new members
   └─ For each member NOT in old roster:
      ├─ If not own feed → watch_feed() (if active conversation)
      └─ Pull feed via handle_feed_change()
```

**Key optimization:** Only newly added member feeds are pulled — not all feeds. This avoids O(N) DHT reads on every roster change.

### Watch Renewal — `renew_watch(key)`

Triggered when `VeilidValueChange.count == 0` (Veilid's signal that the watch expired).

```
1. Determine subkey range:
   ├─ Feed (in ACTIVE_FEED_WATCHES) → subkey 0
   └─ Manifest (in WATCHED_CONVERSATIONS) → subkeys 0-1
2. Re-issue watch_dht_values (record already open)
```

### Network Reattach — `reestablish_watches()`

Veilid drops all active watches on network detach. When reattachment occurs with `public_internet_ready`:

```
1. Snapshot WATCHED_CONVERSATIONS keys
2. For each manifest key:
   ├─ Re-open DHT record
   └─ Re-watch subkeys 0-1

3. Snapshot ACTIVE_FEED_WATCHES entries
4. For each feed key:
   ├─ Re-open DHT record
   └─ Re-watch subkey 0
```

### Stopping Watches — `unwatch_conversation(key)`

```
1. Remove key from WATCHED_CONVERSATIONS
2. Collect feed keys where manifest_key == key from ACTIVE_FEED_WATCHES
3. Remove collected keys from ACTIVE_FEED_WATCHES
4. For manifest record:
   ├─ cancel_dht_watch(key, subkeys 0-1)
   └─ close_dht_record(key)
5. For each feed record:
   ├─ cancel_dht_watch(feed_key, subkey 0)
   └─ close_dht_record(feed_key)
```

### Logout Cleanup — `cancel_all_watches()`

```
1. Drain WATCHED_CONVERSATIONS → Vec<String>
2. Drain ACTIVE_FEED_WATCHES → Vec<String> (keys only)
3. For each manifest: cancel_dht_watch + close_dht_record
4. For each feed: cancel_dht_watch + close_dht_record
```

## Direct Peer Signaling Integration

`PeerSignal::NewData { conv_key, feed_key }` provides a low-latency (~50ms) notification path via Veilid `app_message` that bypasses DHT watch latency:

```
Sender writes to feed DHT
  │
  ├─► Enqueue PendingOperation (durable)
  │
  └─► send_signal(PeerSignal::NewData { conv_key, feed_key })
       │
       ▼ app_message (private route, ~50ms)
       │
       Receiver: app_message handler
       └─► spawn handle_feed_change(feed_key, conv_key, subkey 0)
```

The DHT watch system serves as the **durable fallback** — if the peer is offline when the `app_message` is sent, the DHT `ValueChange` notification will fire when they come online and their watch is active.

## Key Files

| File | Responsibility |
|---|---|
| `veilid/core/watches.rs` | Watch lifecycle: start, stop, renew, reestablish, cancel |
| `veilid/core/updates.rs` | `VeilidUpdate` processing, renewal trigger, dispatcher handoff |
| `veilid/change_dispatcher.rs` | Coalescing dispatcher with semaphore concurrency limit |
| `veilid/dht_watcher/identity_watcher.rs` | Three-way dispatch: manifest / feed / identity |
| `veilid/dht_watcher/chat_watcher.rs` | `handle_feed_change()` and `handle_manifest_change()` |
| `veilid/core/app_message.rs` | `PeerSignal::NewData` → direct `handle_feed_change()` call |
