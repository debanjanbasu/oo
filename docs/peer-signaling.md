# Peer Signaling Architecture

Ephemeral peer-to-peer signals sent via Veilid's `app_message` for instant delivery (~50 ms). These are **fire-and-forget accelerators** — DHT remains the durable fallback for offline peers.

## Key Files

| File | Purpose |
|------|---------|
| `src/veilid/peer_signal.rs` | `PeerSignal` enum, wire format, route lifecycle, `send_signal()` |
| `src/veilid/core/app_message.rs` | Incoming `AppMessage` → `PeerSignal` dispatch |
| `src/veilid/core/invite.rs` | Conversation invite/join handlers, `publish_local_route()` |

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
                              ┌────────────┬───────────┬───────────┬───┴────────┐
                              ▼            ▼           ▼           ▼            ▼
                          Typing/     ReadUpTo     NewData    Invite        Join
                          StopTyping  update       spawn      spawn         spawn
                          update      CONVO_META   handle_    handle_       handle_
                          CONVO_META  (if newer)   feed_      conversation  conversation
                          (in-memory)              change()   _invite()     _join()
```

---

## PeerSignal Enum

```rust
pub enum PeerSignal {
    Typing       { conv_key: RecordKey },
    StopTyping   { conv_key: RecordKey },
    ReadUpTo     { conv_key: RecordKey, timestamp: u64 },
    NewData      { conv_key: RecordKey, feed_key: RecordKey },
    ConversationInvite { manifest_key: RecordKey },
    ConversationJoin   { manifest_key: RecordKey, feed_key: RecordKey },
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
| `ConversationJoin` | app_message | Triggers DHT record mutations | ✓ Via DHT |

**Not a signal:** Message content goes through the sync pipeline (`save local → enqueue → drain → DHT`), never through peer signaling.

---

## Wire Format

Each signal is a compact binary blob: `[1-byte tag][length-prefixed keys][optional payload]`.

### Tag Bytes

| Tag | Variant |
|-----|---------|
| `0x01` | Typing |
| `0x02` | StopTyping |
| `0x03` | ReadUpTo |
| `0x04` | NewData |
| `0x05` | ConversationInvite |
| `0x06` | ConversationJoin |

### Key Encoding

`RecordKey` values are encoded as length-prefixed UTF-8 strings (the key's display representation):

```
[1 byte: string length][N bytes: key string UTF-8]
```

### Layouts

```
Typing / StopTyping:
  [tag: 1B][conv_key_len: 1B][conv_key: NB]

ReadUpTo:
  [tag: 1B][conv_key_len: 1B][conv_key: NB][timestamp: 8B LE]

NewData / ConversationJoin:
  [tag: 1B][key1_len: 1B][key1: NB][key2_len: 1B][key2: NB]

ConversationInvite:
  [tag: 1B][manifest_key_len: 1B][manifest_key: NB]
```

---

## Private Route Lifecycle

### Creating & Publishing (local)

1. **`create_local_route()`** — Called on Veilid attach/reconnect. Creates a new Veilid private route, releases any prior route, caches the `RouteId` in a `tokio::RwLock<Option<LocalRoute>>` behind a `OnceLock`. Returns the route blob.

2. **`publish_route_to_dht(dht_key, keypair, blob)`** — Writes route blob to identity DHT record subkey 5. Payload format: `[timestamp_ms: 8B LE][route_blob]`. Uses `store_unencrypted` (route blobs are already opaque to non-holders).

3. **`publish_local_route()`** (in `invite.rs`) — Orchestrator that calls `create_local_route()` then `publish_route_to_dht()` with the current user's identity key and keypair.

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

---

## Receiving Signals

Veilid delivers `VeilidUpdate::AppMessage` → `handle_app_message(message: &[u8])`:

1. Parse bytes via `PeerSignal::from_bytes()` — unparseable messages are logged and dropped
2. Dispatch by variant:

| Variant | Handler | Threading |
|---------|---------|-----------|
| `Typing` | Update `CONVERSATION_META` global signal (`typing_at = now`) | Synchronous, only if conversation is watched |
| `StopTyping` | Update `CONVERSATION_META` (`typing_at = 0`) | Synchronous |
| `ReadUpTo` | Update `CONVERSATION_META` (`read_up_to`, `read_at`) only if timestamp advances | Synchronous |
| `NewData` | `spawn` → `handle_feed_change()` for targeted single-feed pull | Async (Dioxus runtime) |
| `ConversationInvite` | `spawn` → `handle_conversation_invite()` | Async (Dioxus runtime) |
| `ConversationJoin` | `spawn` → `handle_conversation_join()` | Async (Dioxus runtime) |

### Conversation Invite Flow

```
Received ConversationInvite { manifest_key }
  │
  ├─ Load manifest + roster from DHT
  ├─ Verify self is in roster with empty feed_key
  ├─ Create own participant feed record
  ├─ Update roster with own feed_key
  ├─ Save manifest + roster locally
  ├─ Add to ConversationIndex + ContactList
  └─ Send ConversationJoin { manifest_key, feed_key } back to inviter
```

### Conversation Join Flow

```
Received ConversationJoin { manifest_key, feed_key }
  │
  ├─ Reload roster from DHT (now contains joiner's feed_key)
  ├─ Save updated roster locally
  └─ Start watching conversation (watch_conversation)
```

---

## How to Add a New Signal Type

### 1. Add the variant

In `src/veilid/peer_signal.rs`, add a new variant to `PeerSignal`:

```rust
pub enum PeerSignal {
    // ... existing variants ...
    MyNewSignal { conv_key: RecordKey, some_data: u64 },
}
```

### 2. Assign a tag byte

Add the next sequential tag constant:

```rust
const TAG_MY_NEW_SIGNAL: u8 = 0x07;
```

> **Rule:** Never reuse a tag value. Always use the next available byte.

### 3. Implement serialization

Add arms to `to_bytes()` and `from_bytes()` in the `PeerSignal` impl block, following existing patterns. Use `key_to_wire()`/`key_from_wire()` for `RecordKey` fields and little-endian bytes for integers.

### 4. Add the dispatch handler

In `src/veilid/core/app_message.rs`, add a match arm in `handle_app_message()`:

```rust
peer_signal::PeerSignal::MyNewSignal { conv_key, some_data } => {
    // Synchronous for in-memory updates, or spawn for async work
    spawn(async move {
        handle_my_new_signal(conv_key, some_data).await;
    });
}
```

### 5. Add send-side call

At the call site (component, hook, or handler), send the signal:

```rust
peer_signal::send_signal(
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
- [ ] `handle_app_message()` dispatch arm added
- [ ] Send-side integration at call site
- [ ] Docs updated (this file, AGENTS.md, README.md)
