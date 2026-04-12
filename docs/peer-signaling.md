# Peer Signaling Architecture

Ephemeral peer-to-peer signals sent via Veilid's `app_message` for instant delivery (~50 ms). These are **fire-and-forget accelerators** — DHT remains the durable fallback for offline peers.

## Key Files

| File | Purpose |
|------|---------|
| `src/chat/signal/mod.rs` | Public signaling facade and exports |
| `src/chat/signal/wire.rs` | `PeerSignal` enum + wire format |
| `src/chat/signal/routes.rs` | Route lifecycle + `send_signal()` + `publish_local_route()` |
| `src/chat/signal/dispatch.rs` | `handle_app_message()` dispatch |
| `src/chat/invite.rs` | Conversation invite handlers (`handle_conversation_invite`) |
| `src/chat/hooks.rs` | Send-side UI integration (`signal_all_peers()`) |

---

## Signal Flow

```
┌──────────┐    to_bytes()    ┌──────────────┐   app_message()   ┌──────────────┐
│  Sender  │ ──────────────►  │  Veilid API  │ ────────────────► │  Veilid API  │
│          │                  │  (routing     │                   │  (peer node) │
│ send_    │  resolve_peer_   │   context)    │   private route   │              │
│ signal() │  route() first   └──────────────┘                   └──────┬───────┘
└──────────┘                                                            │
                                                                        ▼
                                                              VeilidUpdate::AppMessage
                                                                        │
                                                                        ▼
                                                              ┌─────────────────┐
                                                              │ handle_app_     │
                                                              │ message()       │
                                                              │ from_bytes() →  │
                                                              │ match variant   │
                                                              └────────┬────────┘
                                                                       │
                              ┌────────────┬───────────┬───────────┬───┘
                              ▼            ▼           ▼           ▼
                          Typing/     ReadUpTo     NewData    Invite
                          StopTyping  update       spawn      spawn
                          update      CONVO_META   handle_    handle_
                          CONVO_META  (if newer)   conv_      conversation
                          (in-memory)              change()   _invite()
```

---

## PeerSignal Enum

```rust
pub enum PeerSignal {
    Typing             { conv_key: RecordKey },
    StopTyping         { conv_key: RecordKey },
    ReadUpTo           { conv_key: RecordKey, timestamp: u64 },
    NewData            { conv_key: RecordKey, member_subkey: u32 },
    ConversationInvite { manifest_key: RecordKey, inviter_key: RecordKey },
}
```

### Durability Classification

| Signal | Transport | DHT Persistence | Offline Delivery |
|--------|-----------|-----------------|------------------|
| `Typing` | app_message only | None | ✗ Lost |
| `StopTyping` | app_message only | None | ✗ Lost |
| `ReadUpTo` | app_message + DHT | Persisted to DHT for cross-device sync | ✓ Via DHT |
| `NewData` | app_message + DHT watch | DHT watch as fallback | ✓ Via DHT watch |
| `ConversationInvite` | app_message | Triggers DHT record mutations | ✓ Via DHT |

**Not a signal:** Message content goes through the sync pipeline (`save local → enqueue → drain → DHT`), never through peer signaling.

---

## Wire Format

Each signal is a compact binary blob: `[1-byte tag][fixed-width keys][optional payload]`.

### Tag Bytes

| Tag | Variant |
|-----|---------|
| `0x01` | Typing |
| `0x02` | StopTyping |
| `0x03` | ReadUpTo |
| `0x04` | NewData |
| `0x05` | ConversationInvite |

### Key Encoding

`RecordKey` values are encoded as fixed-width bytes (the key's raw representation):

```
[4 bytes: kind][32 bytes: key] = 36 bytes per RecordKey
```

### Layouts

```
Typing / StopTyping:
  [tag: 1B][conv_key: 36B]

ReadUpTo:
  [tag: 1B][conv_key: 36B][timestamp: 8B LE]

NewData:
  [tag: 1B][conv_key: 36B][member_subkey: 4B LE]

ConversationInvite:
  [tag: 1B][manifest_key: 36B][inviter_key: 36B]
```

---

## Private Route Lifecycle

### Creating & Publishing (local)

1. **`create_local_route()`** — Called on Veilid attach/reconnect. Creates a new Veilid private route, releases any prior route, caches the `RouteId` in a `tokio::RwLock<Option<LocalRoute>>` behind a `OnceLock`. Returns the route blob.

2. **`publish_route_to_dht(dht_key, keypair, blob)`** — Read-modify-write to identity DHT record subkey 8. Reads existing multi-device entries, adds/replaces this device's entry (keyed by `device_id()`), prunes stale entries (> `FRESHNESS_MS`), and writes back. Uses `store_unencrypted` (route blobs are already opaque to non-holders).

3. **Multi-device binary format** (subkey 8): `[entry_count: u32 LE]` followed by per-device entries: `[device_id_len: u16 LE][device_id][timestamp: u64 LE][blob_len: u32 LE][blob]`. Backward-compatible: legacy single-entry format (`[timestamp: u64 LE][blob]`) is auto-detected and parsed as a single `"legacy"` device entry.

4. **`publish_local_route()`** (in `signal.rs`) — Orchestrator that calls `create_local_route()` then `publish_route_to_dht()` with the current user's identity key and keypair.

5. **`release_local_route()`** — Releases the private route on shutdown/logout.

### Resolving Peer Routes (remote, multi-device)

**`resolve_peer_routes(identity_key) -> Vec<RouteId>`**:

1. Fetch all entries from DHT via `load_routes_from_dht(identity_key)` — filters stale entries (> `FRESHNESS_MS`)
2. Check per-device cache (`HashMap<Arc<str>, CachedRoute>`, key = `"{identity}:{device_id}"`)
3. If cached and < `CACHE_TTL_MS` old → use cached `RouteId`
4. On cache miss → import blob via `api.import_remote_private_route(blob)` → `RouteId`
5. Cache each `RouteId` with current timestamp
6. Return all resolved `RouteId`s (one per device)

**Cache eviction:**
- `evict_routes_for_identity(identity_key)` — Removes all device entries for an identity + releases `RouteId`s. Called when all routes fail.
- `clear_route_cache()` — Drains all entries. Called on logout.

**Configuration** (`config::route`):
- `FRESHNESS_MS` — 120s, max age of a route entry in DHT
- `SEND_TIMEOUT_MS` — 500ms, per-route fast-fail timeout
- `MAX_ENTRIES` — 16, max device entries per identity in subkey 8
- `CACHE_TTL_MS` — 120s, resolved route cache lifetime

---

## Sending Signals

**`send_signal(identity_key, signal) -> bool`**:

```
resolve_peer_routes(identity_key)
  └─ DHT fetch → Vec<RouteId> (one per device)
       │
       ▼
for each route_id:
  └─ timeout(500ms, rc.app_message(Target::RouteId(route_id), bytes))
       │
       ├─ Ok(Ok(())) → any_ok = true
       ├─ Ok(Err(_)) → warn, continue
       └─ Err(timeout) → warn, continue
           │
           ▼
all failed → evict_routes_for_identity(), return false
any succeeded → return true
```

Fan-out delivery: signal is sent to **all** device routes for the peer with a 500ms per-route timeout. Returns `true` if at least one device received it. If all fail, the route cache is evicted so the next attempt re-resolves from DHT.

**Group-aware sending:** `hooks.rs` uses `signal_all_peers()` to send signals to ALL peers in a conversation, not just a single contact. This ensures group conversations receive consistent updates.

---

## Receiving Signals

Veilid delivers `VeilidUpdate::AppMessage` → `handle_app_message(message: &[u8])` in `signal/dispatch.rs`:

1. Parse bytes via `PeerSignal::from_bytes()` — unparseable messages are logged and dropped
2. Dispatch by variant:

| Variant | Handler | Threading |
|---------|---------|-----------|
| `Typing` | Update `CONVERSATION_META` (`typing_at = now`, increment `typers_count`) | Synchronous, only if conversation is watched |
| `StopTyping` | Decrement `typers_count`; only zero `typing_at` when count reaches 0 | Synchronous |
| `ReadUpTo` | Update `CONVERSATION_META` (`read_up_to`, `read_at`) only if timestamp advances | Synchronous |
| `NewData` | `spawn` → `handle_conversation_change()` from `chat/watcher.rs` for targeted single-subkey pull | Async (Dioxus runtime) |
| `ConversationInvite` | `spawn` → `handle_conversation_invite()` from `chat/invite.rs` | Async (Dioxus runtime) |

### Group-Safe Typing

Typing indicators use `typers_count` to track how many peers are currently typing. When a `Typing` signal arrives, the count increments and `typing_at` is set to now. When `StopTyping` arrives, the count decrements — `typing_at` is only zeroed when no peers remain typing. This prevents one peer's `StopTyping` from canceling another's active typing indicator.

### Conversation Invite Flow

```
Received ConversationInvite { manifest_key, inviter_key }
  │
  ├─ Resolve conversation secret from key ring (DH unwrap with inviter_key)
  ├─ Load manifest + roster from DHT
  ├─ Write initial feed meta to own subkeys in SMPL record
  ├─ Save conversation locally
  └─ Signal all existing members with NewData
```

---

## How to Add a New Signal Type

### 1. Add the variant

In `src/chat/signal/wire.rs`, add a new variant to `PeerSignal`:

```rust
pub enum PeerSignal {
    // ... existing variants ...
    MyNewSignal { conv_key: RecordKey, some_data: u64 },
}
```

### 2. Assign a tag byte

Add the next sequential tag constant:

```rust
const TAG_MY_NEW_SIGNAL: u8 = 0x06;
```

> **Rule:** Never reuse a tag value. Always use the next available byte.

### 3. Implement serialization

Add arms to `to_bytes()` and `from_bytes()` in the `PeerSignal` impl block, following existing patterns. Use `key_to_wire()`/`key_from_wire()` for `RecordKey` fields (fixed-width 36 bytes) and little-endian bytes for integers.

### 4. Add the dispatch handler

In `src/chat/signal/dispatch.rs`, add a match arm in `handle_app_message()`:

```rust
PeerSignal::MyNewSignal { conv_key, some_data } => {
    // Synchronous for in-memory updates, or spawn for async work
    spawn(async move {
        handle_my_new_signal(conv_key, some_data).await;
    });
}
```

### 5. Add send-side call

In the relevant hook or handler, send the signal via `signal_all_peers()` for group-aware delivery:

```rust
send_signal(
    peer_identity_key,
    &PeerSignal::MyNewSignal { conv_key, some_data: 42 },
).await;
```

### 6. Update documentation

- Add the variant to the tag table and durability table in this document
- Update `AGENTS.md` if the signal changes the DHT subkey map or sync pipeline
- Update `README.md` if it affects the architecture overview
