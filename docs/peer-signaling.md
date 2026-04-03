# Peer Signaling Architecture

Ephemeral peer-to-peer signals sent via Veilid's `app_message` for instant delivery (~50 ms). These are **fire-and-forget accelerators** — DHT remains the durable fallback for offline peers.

## Key Files

| File | Purpose |
|------|---------|
| `src/chat/signal.rs` | `PeerSignal` enum, wire format, route lifecycle, `send_signal()`, `handle_app_message()`, `publish_local_route()` |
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

2. **`publish_route_to_dht(dht_key, keypair, blob)`** — Writes route blob to identity DHT record subkey 8. Payload format: `[timestamp_ms: 8B LE][route_blob]`. Uses `store_unencrypted` (route blobs are already opaque to non-holders).

3. **`publish_local_route()`** (in `signal.rs`) — Orchestrator that calls `create_local_route()` then `publish_route_to_dht()` with the current user's identity key and keypair.

4. **`release_local_route()`** — Releases the private route on shutdown/logout.

### Resolving Peer Routes (remote)

**`resolve_peer_route(identity_key)`**:

1. Check in-memory cache (`HashMap<String, CachedRoute>`)
2. If cached and < 5 minutes old (TTL = 300,000 ms) → return cached `RouteId`
3. On cache miss → `load_route_from_dht(identity_key)`:
   - Open peer's identity record read-only
   - Read subkey 5, extract `[timestamp][blob]`
   - Discard if timestamp > 10 minutes old (staleness = 600,000 ms)
4. Import blob via `api.import_remote_private_route(blob)` → `RouteId`
5. Cache the `RouteId` with current timestamp

**Cache eviction:**
- `evict_route(identity_key)` — Removes one entry + releases `RouteId`. Called on send failure.
- `clear_route_cache()` — Drains all entries. Called on logout.

---

## Sending Signals

**`send_signal(identity_key, signal) -> bool`**:

```
resolve_peer_route(identity_key)
  └─ cache hit or DHT fetch + import
       │
       ▼
api.routing_context()
  └─ rc.app_message(Target::RouteId(route_id), signal.to_bytes())
       │
       ├─ Ok(()) → return true
       └─ Err(_) → evict_route(identity_key), return false
```

Fire-and-forget: callers should not retry. If the peer is unreachable, DHT watches handle eventual consistency.

**Group-aware sending:** `hooks.rs` uses `signal_all_peers()` to send signals to ALL peers in a conversation, not just a single contact. This ensures group conversations receive consistent updates.

---

## Receiving Signals

Veilid delivers `VeilidUpdate::AppMessage` → `handle_app_message(message: &[u8])` in `signal.rs`:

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

In `src/chat/signal.rs`, add a new variant to `PeerSignal`:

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

In `src/chat/signal.rs`, add a match arm in `handle_app_message()`:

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

### Checklist

- [ ] New variant added to `PeerSignal` enum
- [ ] Tag constant assigned (next sequential `0x__`)
- [ ] `to_bytes()` arm implemented
- [ ] `from_bytes()` arm implemented
- [ ] `handle_app_message()` dispatch arm added in `signal.rs`
- [ ] Send-side integration at call site
- [ ] Docs updated (this file, AGENTS.md, README.md)
