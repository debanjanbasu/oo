# DHT Watch System — Architecture

## Overview

The watch system subscribes to Veilid DHT `ValueChange` notifications for conversation records, enabling real-time message delivery and roster updates without polling. It uses an **O(1) per conversation** strategy: each conversation is a single SMPL record — one watch covers all subkeys (manifest, roster, key ring, and all member feeds).

## Tracking State

A single process-level `LazyLock<Mutex<ConversationManager>>` (`CONV_MANAGER` in `main.rs`) tracks active watches:

| Collection | Type | Contents |
|---|---|---|
| `ConversationManager.active` | `HashSet<Arc<str>>` | SMPL record keys for all watched conversations |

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
                             │ user/watcher.rs :: handle_dht_change()
                             ▼
┌─────────────────────────────────────────────────────────────────────┐
│  user/watcher.rs :: handle_dht_change()                             │
│                                                                     │
│  Dispatch by key lookup:                                            │
│                                                                     │
│  ┌─ is_watched_conversation(key) ──► handle_conversation_change()   │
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
              │  • all subkeys      │
              │    (None = watch    │
              │     entire record)  │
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
1. Check is_active(key) → skip if already watched (idempotent)

2. Insert key into HashSet

3. Open DHT record (read-only, no keypair)

4. watch_dht_values(key, None)    ← None = all subkeys
   └─ On failure: remove from set, close record
```

Because each conversation is a single SMPL record (3 owner subkeys + 2 per member), watching with `None` (all subkeys) covers manifest, roster, key ring, and every member's feed — **one watch per conversation**.

### SMPL Record Layout

```
Subkey 0: Manifest (owner)
Subkey 1: Roster (owner)
Subkey 2: Key Ring (owner)
Subkey 3+: Member feeds (2 subkeys per member: feed meta + head page)
```

### Receiving Changes — `process_updates()`

The Veilid update callback (`update_callback`) forwards events through a buffered `mpsc` channel (capacity 100) to `process_updates()`, which runs in a dedicated task.

For `VeilidUpdate::ValueChange`:

1. **Watch renewal check**: If `change.count == 0` and the key is watched → spawn `renew_watch()` (the watch expired, re-issue it)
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

Two-way branch based on key membership:

| Key location | Handler | Action |
|---|---|---|
| `is_watched_conversation(key)` | `handle_conversation_change()` | Subkey-based dispatch (roster, member feeds) |
| User's own identity key | Identity pull | Profile/security/child record sync |

### Conversation Change Handling — `handle_conversation_change()`

Dispatches by changed subkey within the single SMPL record:

| Subkey | Handler | Action |
|---|---|---|
| 1 (roster) | `handle_roster_change()` | Load manifest+roster from DHT, save locally |
| ≥3 (member subkeys) | Inline in `handle_conversation_change()` | Message merge (deduped by member index) |

### Member Feed Change (inline in `handle_conversation_change()`)

```
1. Deduplicate by member index (derived from subkey)
2. Load remote head page from DHT via sync_manager::with_record
3. Load local page (or create empty)
4. Merge messages by seq + sender dedup
5. Save merged page locally
6. Update CONVERSATION_META.last_feed_update
```

### Roster Change — `handle_roster_change()`

```
1. Load manifest + roster from DHT
2. Save updated roster locally
```

### Watch Renewal — `renew_watch(key)`

Triggered when `VeilidValueChange.count == 0` (Veilid's signal that the watch expired).

```
1. Re-issue watch_dht_values(key, None)    ← all subkeys (record already open)
```

### Network Reattach — `reestablish_watches()`

Veilid drops all active watches on network detach. When reattachment occurs with `public_internet_ready`:

```
1. Iterate all active keys in HashSet
2. For each key:
   ├─ Re-open DHT record
   └─ Re-watch all subkeys (None)
```

### Stopping Watches — `unwatch_conversation(key)`

```
1. Remove key from HashSet
2. cancel_dht_watch(key)
3. close_dht_record(key)
```

### Logout Cleanup — `cancel_all_watches()`

```
1. Drain HashSet → `Vec<Arc<str>>`
2. For each key:
   ├─ cancel_dht_watch(key)
   └─ close_dht_record(key)
```

### Active Check — `is_watched_conversation(key)`

O(1) lookup against the `HashSet<Arc<str>>`. Used by `user/watcher.rs` to route `ValueChange` events to conversation handling vs identity handling.

## Direct Peer Signaling Integration

`PeerSignal::NewData { conv_key, member_subkey }` provides a low-latency (~50ms) notification path via Veilid `app_message` that bypasses DHT watch latency:

```
Sender writes to SMPL record
  │
  ├─► Enqueue PendingOperation (durable)
  │
  └─► send_signal(PeerSignal::NewData { conv_key, member_subkey })
       │
       ▼ app_message (private route, ~50ms)
       │
       Receiver: handle_app_message() in chat/signal/dispatch.rs
       └─► dispatch through handle_conversation_change(conv_key, subkey)
```

The DHT watch system serves as the **durable fallback** — if the peer is offline when the `app_message` is sent, the DHT `ValueChange` notification will fire when they come online and their watch is active.

## Key Files

| File | Responsibility |
|---|---|
| `chat/manager.rs` | Watch lifecycle: `watch_conversation`, `unwatch_conversation`, `renew_watch`, `reestablish_watches`, `cancel_all_watches`, `is_watched_conversation` |
| `chat/watcher.rs` | Change handling: `handle_conversation_change`, `handle_roster_change`, `merge_remote_page` |
| `chat/signal/mod.rs` | `PeerSignal` enum + signaling facade exports |
| `chat/signal/dispatch.rs` | `handle_app_message()` dispatch |
| `veilid/core/updates.rs` | `VeilidUpdate` processing, renewal trigger, dispatcher handoff |
| `veilid/change_dispatcher.rs` | Coalescing dispatcher with semaphore concurrency limit |
| `user/watcher.rs` | Two-way dispatch: conversation vs identity |
