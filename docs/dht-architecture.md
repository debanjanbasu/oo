# DHT Record Architecture

This document describes how oo stores and encrypts data on the Veilid Distributed Hash Table (DHT).

## Overview

Every piece of persistent data in oo lives either in a **DHT record** (decentralized, cross-device) or in **Veilid TableDB** (local-only). DHT records use `DHTSchema::dflt(N)` — a single-writer schema with N subkeys, each holding up to ~32 KB of independently addressable data.

All DHT operations go through a cached `RoutingContext` with `with_default_safety()` enabled, meaning reads and writes are anonymized via Veilid safety routes. DHT storage nodes cannot identify the requesting node.

## Key Source Files

| File | Purpose |
|------|---------|
| `veilid/dht_store.rs` | Generic DHT CRUD — compress, encrypt, read, write |
| `veilid/dht_sync/identity.rs` | Identity record creation, child record resolution, re-encryption |
| `veilid/dht_sync/chat_records.rs` | Conversation manifest, roster, and feed record CRUD |
| `veilid/sync_manager.rs` | Record open/close lifecycle with guaranteed cleanup |
| `models/sync.rs` | CRDT types (`SyncProfile`, `SyncPointers`, `FeatureId`, etc.) |
| `helpers/sync/store_trait.rs` | `DhtSubkey` and `DhtSyncableChild` traits |
| `queue/context.rs` | `DhtContext` — bundles key + keypair + secret for drain loop dispatch |

---

## Identity Record — `DFLT(16)`

Each user has exactly one identity record with 16 subkeys. The record is created with the user's identity `KeyPair`, so all writes require that keypair.

### Subkey Map

| Subkey | Name | Encryption | Compression | CRDT | Contents |
|--------|------|-----------|-------------|------|----------|
| 0 | Profile | AEAD | zstd + Structured dict | Automerge | `SyncProfile`: username, DOB, terms_accepted |
| 1 | Security | AEAD | zstd + Structured dict | Automerge | `SyncSecurity`: PIN hash, biometrics flag |
| 2 | App State | AEAD | zstd + Structured dict | Automerge | `SyncAppState`: nav bar order |
| 3 | Keypair Blob | None (already password-encrypted) | zstd + Plain dict | None | `nonce_len_LE ‖ nonce ‖ encrypted_keypair` |
| 4 | Registry / Pointers | AEAD | zstd + Structured dict | Automerge | `SyncPointers`: feature_id → child record map + dict_version |
| 5 | Route Blob | None | None | None | `timestamp_LE ‖ route_blob` for direct peer signaling |
| 6 | Dict Blob (Chat) | AEAD | zstd + Plain dict (no domain dict) | None | Trained zstd dictionary for Chat domain |
| 7 | Dict Blob (Structured) | AEAD | zstd + Plain dict (no domain dict) | None | Trained zstd dictionary for Structured domain |
| 8–15 | Reserved | — | — | — | Future use |

**Subkey constants** are defined in `veilid/dht_sync/identity.rs`:

```rust
const SUBKEY_PROFILE:   u32 = 0;
const SUBKEY_SECURITY:  u32 = 1;
const SUBKEY_APP_STATE: u32 = 2;
const SUBKEY_KEYPAIR:   u32 = 3;
const SUBKEY_POINTERS:  u32 = 4;
```

### Special Subkeys

- **Subkey 3 (Keypair Blob)**: The keypair is already encrypted with the user's password before storage. It goes through `store_unencrypted()` which applies only Plain-domain zstd compression — no AEAD layer, since the blob is pre-encrypted.
- **Subkey 5 (Route Blob)**: Stored without encryption or compression. Contains the Veilid private route blob for `app_message` delivery, prefixed with a timestamp.
- **Subkeys 6–7 (Dictionary Blobs)**: Use `store_encrypted_no_dict()` / `load_opt_no_dict()` — AEAD-encrypted but compressed with `CompressionDomain::Plain` only. This avoids circular dependency (can't use a trained dictionary to compress the dictionary itself).

---

## Child Record Registry Pattern

The identity record's 16 subkeys can hold ~128 KB total, which is insufficient for features with unbounded data. The **Registry** (subkey 4, `SyncPointers`) solves this by mapping feature identifiers to independent child DHT records.

### How It Works

`SyncPointers` is an Automerge CRDT with:

```rust
pub struct SyncPointers {
    pub pointers: HashMap<FeatureId, ChildPointer>,
    pub dict_version: u64,
}

pub struct ChildPointer {
    pub key: String,       // DHT RecordKey as string
    pub subkey_count: u16, // Expected DFLT(N)
}
```

### FeatureId Enum

```rust
pub enum FeatureId {
    Totp,
    Contacts,
    Conversations,
    Feeds,
}
```

### Resolution Flow

`resolve_child_key_for::<T>()` in `identity.rs` handles lookup, creation, and migration:

1. **Check cache** — reads `USER` global signal for cached `SyncPointers` (avoids DHT round-trip).
2. **Check registry** — looks up `T::FEATURE_ID` in `pointers`. If found and key parses, returns it.
3. **Create if missing** — calls `ensure_child_record()` which creates a new `DFLT(T::CHILD_SUBKEYS)` record owned by the same identity keypair.
4. **Migrate if schema changed** — if `ChildPointer.subkey_count != T::CHILD_SUBKEYS`, creates a fresh record with the new count.
5. **Persist** — writes updated `SyncPointers` back to DHT subkey 4 and updates the local `USER` cache.

### DhtSyncableChild Trait

Any type stored in a child record implements:

```rust
pub trait DhtSyncableChild: DhtSyncable {
    const FEATURE_ID: FeatureId;
    const CHILD_SUBKEYS: u16;

    fn child_pointer(pointers: &SyncPointers) -> Option<&ChildPointer>;
    fn set_child_pointer(pointers: &mut SyncPointers, cp: ChildPointer);
}
```

Default implementations delegate to `SyncPointers::pointer_for(Self::FEATURE_ID)`. Child records use the same identity keypair as the parent, so the same writer can update both.

### Currently Registered Children

| Feature | `FeatureId` | Schema | Contents |
|---------|-------------|--------|----------|
| TOTP | `Totp` | `DFLT(2)` | TOTP token list |
| Contacts | `Contacts` | `DFLT(2)` | Contact list |
| Conversations | `Conversations` | `DFLT(2)` | Conversation index |

---

## 3-Layer Conversation Architecture

Conversations use three independent DHT record types, each owned by a specific participant.

### Layer 1: Manifest Record — `DFLT(4)`

Created and owned by the conversation initiator.

| Subkey | Type | Contents |
|--------|------|----------|
| 0 | `ConversationManifest` | title, `owner_identity_key`, `created_at`, `conv_type` |
| 1 | `ConversationRoster` | members array (username, identity_key, feed_key, role, status, joined_at, accepted_seq_end) |
| 2–3 | Reserved | — |

Roles: `Owner`, `Member`. Statuses: `Active`, others TBD. The roster is the single source of truth for who participates and where their feed lives.

### Layer 2: Participant Feed Record — `DFLT(2)`

Each member creates their own feed record using their identity keypair.

| Subkey | Type | Contents |
|--------|------|----------|
| 0 | `ParticipantFeedMeta` | `last_seq`, `last_message_at`, `head_page_key` |
| 1 | Reserved | — |

### Layer 3: Message Page Records — `DFLT(1)`

Each page holds a batch of messages (~24 KB per page). Created by the feed owner.

| Subkey | Type | Contents |
|--------|------|----------|
| 0 | `MessagePage` | messages array, `page_seq_start`, `page_seq_end` |

### Design Principles

- **1:1 is a 2-member group** — no special case. Every conversation has a manifest with a roster.
- **Messages live only in participant-owned feeds** — never in shared records. This guarantees write authorization.
- **Clients merge all feeds locally by timestamp** — each client pulls all active member feeds and sorts.
- **Message ID** = `feed_key:seq` — globally unique within a conversation.

---

## Encryption Pipeline

### Write Path

```
raw bytes
  → zstd compress (level 22, domain-specific trained dictionary)
  → prepend schema version header (u32 LE)
  → AEAD encrypt (random nonce + SharedSecret)
  → prepend nonce bytes
  → set_dht_value()
```

Both compression and encryption run in a single `spawn_blocking` task via `compress_and_encrypt()` to minimize context switches.

### Read Path

```
get_dht_value()
  → extract nonce prefix
  → AEAD decrypt with SharedSecret
  → extract schema version header
  → track version for recompression eligibility
  → zstd decompress (domain-specific trained dictionary)
  → return raw bytes
```

### SharedSecret Derivation

The `SharedSecret` used for AEAD is derived from the user's password:

```
password → Argon2 hash (via Veilid, salted with app pepper OO_APP_PEPPER)
         → derive_shared_secret(password_hash, app_pepper)
         → SharedSecret
```

The pepper is injected at build time via `option_env!("OO_APP_PEPPER")` and stored in `.env`.

### Store Variants

| Function | Compression | Encryption | Use Case |
|----------|-------------|------------|----------|
| `store()` | zstd + domain dict | AEAD | Default — profile, security, app state, pointers, chat data |
| `store_unencrypted()` | zstd + Plain dict | None | Pre-encrypted data (keypair blob) |
| `store_encrypted_no_dict()` | zstd + Plain dict | AEAD | Dictionary blobs (avoids circular dependency) |
| `load_opt()` | decompress + domain dict | AEAD decrypt | Default read |
| `load_opt_no_dict()` | decompress + Plain dict | AEAD decrypt | Dictionary blob read |

### CompressionDomain

Trained zstd dictionaries are domain-specific to maximize compression ratio:

| Domain | Used For |
|--------|----------|
| `Structured` | Profile, security, app state, pointers — JSON-like data |
| `Chat` | Conversation manifests, rosters, feed metadata, messages |
| `Plain` | Keypair blobs, dictionary blobs, generic data |

---

## Record Lifecycle

`sync_manager::with_record()` provides RAII-style record management:

```rust
pub async fn with_record<F, Fut, T>(
    key: RecordKey,
    keypair: Option<KeyPair>,
    f: F,
) -> Result<T>
```

1. Opens the DHT record (`open_record` with optional writer keypair).
2. Runs the async closure `f` with a 30-second timeout.
3. **Always** closes the record — even if `f` errors or times out.
4. Returns the closure's result or a timeout error.

A `with_record_timeout()` variant accepts a custom `Duration`. A convenience `read_subkey()` wraps the open → load → close pattern for single reads.

### Why This Matters

Veilid requires explicit `close_dht_record` calls. Leaked open records consume local resources and can block subsequent opens. `with_record` guarantees cleanup.

---

## Sync Pipeline Integration

All mutations flow through the unified sync pipeline:

```
save locally → enqueue PendingOperation → background drain loop → DhtContext dispatch → DHT write
```

The drain loop in `sync_queue.rs` constructs a `DhtContext` once per operation, which bundles:

```rust
pub struct DhtContext {
    pub user: User,
    pub key: RecordKey,
    pub keypair: KeyPair,
    pub secret: SharedSecret,
}
```

Dispatch methods on `DhtContext`:

| Method | OpType | What It Does |
|--------|--------|-------------|
| `sync_subkey::<T>()` | Subkey ops | Loads local `T`, reconciles with DHT, writes back |
| `sync_child::<T>()` | Child ops | Resolves child key, loads local `T`, syncs to child record |
| `sync_feed_messages()` | `FeedMessages` | Writes head page + feed meta to participant feed |
| `sync_manifest()` | `ManifestSync` | Writes manifest subkey to manifest record |
| `sync_roster()` | `RosterSync` | Writes roster subkey to manifest record |
| `sync_pointers()` | `PointersSync` | Reconciles `SyncPointers` to subkey 4 |
| `write_keypair()` | `KeypairWrite` | Writes keypair blob via `store_unencrypted` |
| `publish_dicts()` | `DictPublish` | Writes dictionary blobs via `store_encrypted_no_dict` |

---

## Adding a New Feature with DHT Storage

### Step 1: Define the Model

Create a struct in `src/models/` with `Reconcile` + `Hydrate` derives (for Automerge CRDT support):

```rust
#[derive(Debug, Clone, Default, Reconcile, Hydrate)]
pub struct MyFeatureData {
    pub field_a: String,
    pub field_b: u64,
}
```

### Step 2: Claim a FeatureId

Add a variant to `FeatureId` in `src/models/sync.rs`:

```rust
pub enum FeatureId {
    Totp,
    Contacts,
    Conversations,
    Feeds,
    MyFeature,  // ← new
}
```

Update `as_str()`, `FromStr`, and `Display` impls.

### Step 3: Implement DhtSyncableChild

In your model file, implement the trait chain:

```rust
impl DhtSyncable for MyFeatureData {
    const DOMAIN: CompressionDomain = CompressionDomain::Structured;

    async fn load_local(key: &[u8]) -> Result<Self> { /* TableDB read */ }
    async fn save_local(&self, key: &[u8]) -> Result<()> { /* TableDB write */ }
}

impl DhtSyncableChild for MyFeatureData {
    const FEATURE_ID: FeatureId = FeatureId::MyFeature;
    const CHILD_SUBKEYS: u16 = 2; // DFLT(2)
}
```

### Step 4: Register the OpType

Add a variant to `OpType` in `models/pending_operation.rs` and handle it in the drain loop dispatch in `queue/context.rs`.

### Step 5: Wire Up Sync

Use `enqueue_user_sync` from `models/user/sync.rs` to queue mutations:

```rust
enqueue_user_sync(&username, &dht_key, OpType::MyFeatureSync, &payload).await?;
```

The drain loop will call `DhtContext::sync_child::<MyFeatureData>()` which handles:
1. Resolving the child record key via the registry
2. Loading local data from TableDB
3. CRDT-reconciling with existing DHT data
4. Writing back to the child DHT record

### Step 6: Update Documentation

Update the subkey map in `README.md` and the key components table in `AGENTS.md`.
