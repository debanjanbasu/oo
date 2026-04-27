# DHT Record Architecture

This document describes how oo stores and encrypts data on the Veilid Distributed Hash Table (DHT).

## Overview

Every piece of persistent data in oo lives either in a **DHT record** (decentralized, cross-device) or in **Veilid TableDB** (local-only). DHT records use `DHTSchema::dflt(N)` — a single-writer schema with N subkeys, each holding up to ~32 KB of independently addressable data.

All DHT operations go through a cached `RoutingContext` with `with_default_safety()` enabled, meaning reads and writes are anonymized via Veilid safety routes. DHT storage nodes cannot identify the requesting node.

## Key Source Files

| File | Purpose |
|------|---------|
| `veilid/store.rs` | Generic DHT CRUD — compress, encrypt, read, write |
| `user/record.rs` | Identity record creation, child record resolution, re-encryption |
| `chat/record.rs` | SMPL conversation record CRUD + conv sync functions |
| `veilid/sync_manager.rs` | Record open/close lifecycle with guaranteed cleanup |
| `user/sync_models.rs` | CRDT types (`SyncProfile`, `SyncPointers`, `FeatureId`, etc.) |
| `storage/store_trait.rs` | `CrdtModel` + `DhtSubkey` traits, dual-format local storage, and DHT merge helpers |
| `sync/handler.rs` | Dynamic handler registry — replaces `execute_operation` match arm in `queue.rs` |
| `sync/mutate.rs` | Unified mutation API: `mutate()` (lock→load→closure→save→enqueue) and `load()` |
| `sync/init.rs` | Handler registration — `register_all_handlers()` called at startup |
| `user/identity_context.rs` | `IdentityContext` — bundles key + keypair + secret for identity sync |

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
| 5 | Dict Meta | AEAD | zstd + Structured dict | Automerge | Dictionary version metadata (`SyncPointers.dict_version`) |
| 6 | Dict Blob (Structured) | AEAD | zstd + Plain dict (no domain dict) | None | Trained zstd dictionary for Structured domain |
| 7 | Dict Bundle (Retained Window) | AEAD | zstd + Plain dict (no domain dict) | None | Retained recent structured dictionaries for cross-device decode window |
| 8 | Route Blob | Unencrypted | None | None | Active route entries for `app_message` delivery: `[entry_count: u32 LE][device_id_len: u16 LE][device_id][timestamp_ms: u64 LE][blob_len: u32 LE][route_blob]...` |
| 9–15 | Reserved | — | — | — | Future use |

**Subkey constants** are defined across multiple files:

| Subkeys | Defined via | Location |
|---------|------------|----------|
| 0–2, 4 | `DhtSubkey` trait impls (`SyncProfile::SUBKEY`, etc.) | `user/sync_models.rs` |
| 3 | `const SUBKEY_KEYPAIR: u32 = 3` | `user/record_identity.rs` |
| 5–7 | `SUBKEY_DICT_META/BLOB/BUNDLE` | `veilid/dict_sync.rs` |
| 8 | `SUBKEY_ROUTE` | `chat/signal/routes_dht.rs` |

### Special Subkeys

- **Subkey 3 (Keypair Blob)**: The keypair is already encrypted with the user's password before storage. It goes through `store_unencrypted()` which applies only Plain-domain zstd compression — no AEAD layer, since the blob is pre-encrypted.
- **Subkey 5 (Dict Meta)**: Dictionary version metadata (`SyncPointers.dict_version`). AEAD-encrypted with Structured dict compression.
- **Subkey 8 (Route Blob)**: Active per-device private-route entries for direct `app_message` delivery. Stored without encryption or compression via `store_unencrypted` as a multi-entry binary list keyed by `device_id`.
- **Subkey 6 (Dictionary Blob)**: Uses `store_encrypted_no_dict()` / `load_opt_no_dict()` — AEAD-encrypted but compressed with `CompressionDomain::Plain` only. This avoids circular dependency (can't use a trained dictionary to compress the dictionary itself).
- **Subkey 7 (Dictionary Bundle)**: Stores the retained recent structured-dictionary window so fresh devices can decode older structured payloads before every row has been rewritten locally.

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

### FeatureId

`FeatureId` is a string-based newtype — any string is a valid feature ID:

```rust
pub struct FeatureId(pub Arc<str>);
// Core: FeatureId::new("totp"), FeatureId::new("contacts"), FeatureId::new("conversations")
// Plugins: FeatureId::new("com.example.todos")
```

### Resolution Flow

`resolve_child_key_for_id()` in `user/record.rs` handles lookup, creation, and migration:

1. **Check cache** — reads `USER` global signal for cached `SyncPointers` (avoids DHT round-trip).
2. **Check registry** — looks up string `feature_id` in `pointers`. If found and key parses, returns it.
3. **Create if missing** — calls `ensure_child_record()` which creates a new `DFLT(child_subkeys)` record owned by the same identity keypair.
4. **Migrate if schema changed** — if `ChildPointer.subkey_count != child_subkeys`, creates a fresh record with the new count.
5. **Persist** — writes updated `SyncPointers` back to DHT subkey 4 and updates the local `USER` cache.

### CrdtModel Trait

```rust
pub trait CrdtModel: Default + Clone + Send + Reconcile + Hydrate + 'static {
    const ID: &'static str;
    const DISPLAY_NAME: &'static str;
    const SUBKEY: u32 = 0;
    const CHILD_SUBKEYS: u16 = 1;
    const OP_TYPE: OpType;
    const SCHEMA_VERSION: u32 = 1;
    fn feature_id() -> FeatureId;
    fn pack(&self) -> Result<Vec<u8>>;
    fn unpack(bytes: &[u8]) -> Result<(Self, u32)>;
}
```

`CrdtModel` lives in `storage/store_trait.rs`. Dual-format local storage + DHT helpers (`load_local`, `save_local`, `save_and_enqueue`, `pull_and_merge`) also live there.

### Currently Registered Children

| Feature | `FeatureId` | Schema | Contents |
|---------|-------------|--------|----------|
| TOTP | `"totp"` | `DFLT(1)` | TOTP token list |
| Contacts | `"contacts"` | `DFLT(1)` | Contact list |
| Conversations | `"conversations"` | `DFLT(1)` | Conversation index |

---

## Conversation Records — SMPL Architecture

Conversations use a single `DHTSchema::smpl(3, members)` record per conversation. 1:1 chats are 2-member groups — no special case. The owner gets 3 subkeys (o_cnt=3); each member gets 2 subkeys.

### Subkey Layout

| Subkey | Writer | Contents |
|--------|--------|----------|
| 0 | Owner | `ConversationManifest` (title, kind, owner_identity_key, created_at) |
| 1 | Owner | `ConversationRoster` (members list with role, status per member) |
| 2 | Owner | `ConversationKeyRing` (per-member DH-wrapped conversation key) |
| 3 + i×2 | Member _i_ | `ParticipantFeedMeta` (last_seq, last_message_at, archive_key, archive_page_count, head_page_start_seq) |
| 3 + i×2 + 1 | Member _i_ | `MessagePage` (messages Vec, page_seq_start/end) |

### Design Principles

- **1:1 is a 2-member group** — no special case. Every conversation has a manifest with a roster.
- **Messages live only in participant-owned subkeys** — write authorization is enforced by Veilid's SMPL schema.
- **Clients merge all active feeds locally by timestamp** — each client pulls all member subkeys and sorts.
- **One watch per conversation** — SMPL puts everything in one record, so a single `watch_dht_values` covers all changes.
- **Conversation key model** — owner generates a random `SharedSecret`, wraps it per-member via DH key exchange, and stores the `ConversationKeyRing` in subkey 2. All subkeys are encrypted with this shared key.
- **Invite acceptance ordering** — accepting a conversation now hydrates manifest/roster/key-ring plus the current member head pages before any local `ConvFeedSync` enqueue can write feed defaults back to DHT. Archive-chain history backfills in a session-scoped background task so accept is not O(history), while full hydration still walks `load_archive_chain()` and now surfaces corrupt archive indexes as explicit errors instead of silently defaulting them away.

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
save locally → enqueue PendingOperation → background drain loop → IdentityContext dispatch → DHT write
```

The drain loop in `sync/queue.rs` constructs an `IdentityContext` once per operation, which bundles:

```rust
pub struct IdentityContext {
    pub user: User,
    pub key: RecordKey,
    pub keypair: KeyPair,
    pub secret: SharedSecret,
}
```

Dispatch uses a **handler registry** (`sync/handler.rs`): `handler::dispatch()` looks up the `OpType` in a global registry populated at startup by `register_all_handlers()` in `sync/init.rs`.
Registration is explicit by group (internal `collect_*` functions called from `register_all_handlers()`):

- `collect_identity_handlers()` — profile/security/app-state/pointers/keypair/dictionary/re-encryption
- `collect_child_handlers()` — `Totp`, `Chat`, `ChatContacts` via `sync_child_crdt::<T>()`
- `collect_conv_handlers()` — conversation SMPL writes
- `collect_system_handlers()` — directory + create-identity free functions

Core `IdentityContext` dispatch methods:

| Method | OpType | What It Does |
|--------|--------|-------------|
| `sync_subkey::<T>()` | Subkey ops | Loads local `T`, reconciles with DHT, writes back |
| `sync_child_crdt::<T>()` | Child ops | Resolves child key, loads local `T`, reconcile-writes to child record |
| `sync_app_state()` | `AppState` | System handler in `sync/init.rs`: loads local `AppState`, maps to `SyncAppState`, writes via `DhtSubkey::write_to()` |
| `sync_pointers()` | `Pointers` | Reconciles `SyncPointers` to subkey 4 |
| `write_keypair()` | `Keypair` | Writes keypair blob via `store_unencrypted` |
| `publish_dicts()` | `DictPublish` | Writes dictionary blobs via `store_encrypted_no_dict` |

Conversation sync functions (`sync_conv_feed`, `sync_conv_manifest`, `sync_conv_roster`, `sync_conv_key_ring`) are standalone functions in `chat/record.rs` that take `(&PendingOperation, &IdentityContext)`.

---

## Adding a New Feature with DHT Storage

### Step 1: Define the Model

Create a struct with `Reconcile` + `Hydrate` derives (for Automerge CRDT support):

```rust
#[derive(Debug, Clone, Default, Reconcile, Hydrate)]
pub struct MyFeatureData {
    pub field_a: String,
    pub field_b: u64,
}
```

### Step 2: Implement `CrdtModel`

Implement the unified `CrdtModel` trait:

```rust
impl CrdtModel for MyFeatureData {
    const ID: &'static str = "my_feature";
    const DISPLAY_NAME: &'static str = "MyFeatureData";
    const CHILD_SUBKEYS: u16 = 1; // DFLT(1)
    const OP_TYPE: OpType = OpType::Model("my_feature");
    fn feature_id() -> FeatureId {
        FeatureId::new("my_feature")
    }
    fn pack(&self) -> Result<Vec<u8>> { /* capnp pack */ }
    fn unpack(bytes: &[u8]) -> Result<Self> { /* capnp unpack */ }
}
```

### Step 3: Register the Handler

Register a handler in `sync/init.rs` (typically in `register_child_handlers()`) that routes your `OpType` to:

```rust
ctx.identity()?.sync_child_crdt::<MyFeatureData>().await
```

### Step 4: Use `mutate()` for Mutations

Use the unified mutation API from `sync/mutate.rs`:

```rust
let ctx = UserCtx::try_current().context("not logged in")?;
mutate::<MyFeatureData, _>(&ctx, |data| {
    data.field_a = "updated".into();
    Ok(MutationResult::modified(()))
})
.await?;
```

`mutate()` handles: lock → load local → apply closure → save local → enqueue `PendingOperation`. The drain loop dispatches via `handler::dispatch()` to your registered handler.

### Step 5: Update Documentation

Update the child record table in this file, `README.md`, and `AGENTS.md`.
