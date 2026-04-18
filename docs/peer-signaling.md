# Peer Signaling Architecture

Ephemeral peer-to-peer signals are sent through Veilid `app_message` for low-latency delivery (~50 ms). They are **accelerators, not the source of truth**: durable state still flows through the local-first sync pipeline and DHT watchers.

Because Veilid private routes keep sender identity anonymous when sender privacy is enabled, conversation-scoped signals cannot trust network-level source metadata. Instead, the app appends an in-band sender proof signed by the sender's identity-record keypair.

## Key Files

| File | Purpose |
|------|---------|
| `src/chat/signal/wire.rs` | `PeerSignal` enum + mixed-version wire format + sender-proof encoding |
| `src/chat/signal/dispatch.rs` | Incoming sender-proof verification + roster-validated dispatch |
| `src/chat/signal/routes.rs` | Route publish/resolve/cache, prepared-payload fanout, and per-identity route expiry for `send_signal()` / `send_prepared_signal()` |
| `src/chat/message_send_flow.rs` | Read-receipt / new-data send-side integration |
| `src/chat/typing_flow.rs` | Typing / stop-typing send-side integration |
| `src/chat/invite.rs` | Durable invite persistence/accept flow, proof-verified invite-ack handling, and sender-signed `NewData` fan-out |

---

## Conversation-Scoped Signal Model

```rust
pub struct SenderProof {
    sender_public_key: PublicKey,
    signature: Signature,
}

pub enum PeerSignal {
    Typing {
        conv_key: RecordKey,
        sender_identity: RecordKey,
        proof: Option<SenderProof>,
    },
    StopTyping {
        conv_key: RecordKey,
        sender_identity: RecordKey,
        proof: Option<SenderProof>,
    },
    ReadUpTo {
        conv_key: RecordKey,
        sender_identity: Option<RecordKey>,
        timestamp: u64,
        proof: Option<SenderProof>,
    },
    NewData {
        conv_key: RecordKey,
        sender_identity: Option<RecordKey>,
        member_subkey: u32,
        proof: Option<SenderProof>,
    },
    ConversationInvite {
        manifest_key: RecordKey,
        inviter_key: RecordKey,
        proof: Option<SenderProof>,
    },
    ConversationInviteAck {
        manifest_key: RecordKey,
        inviter_key: RecordKey,
        invitee_key: RecordKey,
        proof: Option<SenderProof>,
    },
}
```

### Sender-binding rules

All **conversation-scoped** signals must prove the sender before mutating local state:

| Signal | Binding requirement |
|---|---|
| `Typing` / `StopTyping` | valid `proof`, derived sender identity must match the legacy `sender_identity` prefix, and that member must be active in the local roster |
| `ReadUpTo` | same sender-proof + roster-membership check; unsigned legacy frames are dropped |
| `NewData` | same sender-proof + roster-membership check **plus** `member_subkey` must match the sender's roster slot |
| `ConversationInvite` | valid `proof`, derived sender identity must match `inviter_key`, then the invite is persisted account-scoped before pending/auto-accept handling |
| `ConversationInviteAck` | valid `proof`, derived sender identity must match `invitee_key`, and the ack only completes the matching outbound `ConvInviteSignal` work for that `(manifest_key, inviter_key, invitee_key)` |

**Important:** on-wire `sender_identity` is kept for backward compatibility only. Dispatch derives the trusted identity from `proof.sender_public_key` by recomputing the sender's default DFLT(16) identity record key, then checks that the legacy prefix matches.

---

## Mixed-Version Wire Compatibility

All conversation-scoped variants keep the old payload prefix and append sender proof after it:

- the **legacy payload stays first**
- newer senders append `proof` after the old fields
- older receivers ignore trailing bytes and continue to parse the legacy prefix
- newer receivers drop conversation-scoped frames that do not carry a valid proof

### Compatibility window

| Sender | Receiver | Result |
|---|---|---|
| New | New | Full sender-proved behavior |
| New | Old | Old receiver accepts the signal and ignores appended proof bytes |
| Old | New | Conversation-scoped signals are parsed but rejected as unsigned; DHT durability still recovers state |

That keeps durable interoperability during upgrades, but **real-time typing / read receipts / data nudges / invite acks require upgraded senders**.

---

## Wire Format

Each signal is a compact binary blob: `[1-byte tag][fixed-width keys][payload]`.

### Tag bytes

| Tag | Variant |
|-----|---------|
| `0x01` | Typing |
| `0x02` | StopTyping |
| `0x03` | ReadUpTo |
| `0x04` | NewData |
| `0x05` | ConversationInvite |
| `0x06` | ConversationInviteAck |

### `RecordKey` encoding

```text
[4 bytes: kind][32 bytes: key] = 36 bytes per RecordKey
```

### Sender proof encoding

```text
sender_proof
  [public_key_kind: 4]
  [public_key_len: u16 LE][public_key]
  [signature_len: u16 LE][signature]
```

### Layouts

```text
Typing / StopTyping
  [tag][conv_key][sender_identity][sender_proof?]

ReadUpTo (current)
  [tag][conv_key][timestamp][sender_identity?][sender_proof?]

NewData (current)
  [tag][conv_key][member_subkey][sender_identity?][sender_proof?]

ConversationInvite
  [tag][manifest_key][inviter_key][sender_proof?]

ConversationInviteAck
  [tag][manifest_key][inviter_key][invitee_key][sender_proof?]
```

`sender_identity?` is still the backward-compatible prefix for `ReadUpTo` / `NewData`. New senders append `sender_proof` after that prefix.

---

## Sending

### Typing

`typing_flow.rs` emits `Typing` / `StopTyping` with the local identity key. `prepare_signal_bytes()` attaches the sender proof once, and `send_prepared_signal()` reuses that payload across the bounded route fan-out. Delivery is still best-effort and intentionally lossy.

### Read receipts

When a conversation is loaded, `message_send_flow.rs` prepares:

```rust
PeerSignal::ReadUpTo {
    conv_key,
    sender_identity: Some(my_identity_key),
    timestamp,
    proof: None,
}
```

`prepare_signal_bytes()` signs the legacy payload with the current user's identity-record keypair and appends the proof bytes on the wire before the bytes fan out to peers or device routes.

### New data nudges

After a successful local save + queue enqueue, send-side code fans out:

```rust
PeerSignal::StopTyping { ... , proof: None }
PeerSignal::NewData {
    conv_key,
    sender_identity: Some(my_identity_key),
    member_subkey: my_feed_subkey,
    proof: None,
}
```

Invite delivery now uses an explicit ack loop:

- bootstrap enqueues a durable `ConvInviteSignal` op immediately
- the queue signs each outbound `ConversationInvite` with the inviter's identity-record keypair
- the op keeps retrying with backoff until a `ConversationInviteAck` arrives from that invitee
- the receiver sends `ConversationInviteAck` after the invite is durably persisted, so retries stop on receipt even before manual acceptance

Invite acceptance still hydrates manifest/roster/key-ring plus the current member head pages before any `ConvFeedSync` enqueue can publish local defaults, then sends sender-signed `NewData` nudges after local state is saved. Archive history backfills in a session-scoped background task so accept is not O(history).

Signals still fan out to **all** resolved device routes for the peer identity, but the route sends are now bounded-concurrent and reuse one prepared payload buffer per fan-out. Route-cache expiry is lazy/per-identity instead of a full-map prune on every send. If all routes fail, route cache eviction forces the next send to re-resolve from DHT.

---

## Receiving

`handle_app_message()` verifies sender proof before mutating local state:

1. parse `PeerSignal`
2. for conversation-scoped variants, require a `SenderProof`
3. verify the signature over the legacy payload bytes
4. derive the sender's identity record key from `proof.sender_public_key`
5. require that derived identity to match the legacy `sender_identity` prefix
6. load local conversation state and verify roster membership / active status
7. for `NewData`, verify `member_subkey` belongs to that same roster slot
8. only then update typing/read state or trigger `handle_conversation_change()`

### Resulting behavior

| Variant | Post-verification action |
|---|---|
| `Typing` | Update `CONVERSATION_META.typing_peers` only if the conversation is currently watched |
| `StopTyping` | Remove that proved peer from `typing_peers` |
| `ReadUpTo` | Clamp and advance `read_up_to` / `read_at` |
| `NewData` | Trigger a targeted single-member watcher pull |
| `ConversationInvite` | Verify `inviter_key`, persist the invite, ack receipt, then auto-accept known contacts or leave a durable pending invite for manual retry |
| `ConversationInviteAck` | Verify `invitee_key`, then complete the matching outbound invite-delivery queue work |

---

## Durability reminder

Signals are not authoritative storage:

- typing is purely ephemeral
- read receipts are cosmetic hints
- `NewData` is a fast nudge
- invites use a sender-proved `ConversationInvite` + `ConversationInviteAck` loop for durable-enough delivery, but membership/message truth still comes from DHT hydration
- message bodies, feed metadata, roster changes, and archive history still recover through DHT sync + watchers

If a signal is dropped or rejected, correctness falls back to the durable path.
