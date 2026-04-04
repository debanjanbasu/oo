# Advanced Middleware Plan

> **Prerequisite:** [middleware-plan.md](middleware-plan.md) (Phase 1-3 completed).
>
> This is a greenfield rewrite of the sync trait system. Core features and
> future plugins use the same unified API. No backward-compatibility layer.

---

## Executive Summary

Replace `DhtSyncable` + `DhtSyncableChild` + `DhtSubkey` + `Packable` +
`impl_dht_syncable!` with a single unified architecture:

| Layer | What it replaces | Purpose |
|---|---|---|
| `SyncModel` trait | `Packable` + `DhtSyncable` + `DhtSyncableChild` + `impl_dht_syncable!` | One trait for any syncable model (core or plugin) |
| `IdentitySubkey` trait | `DhtSubkey` | Identity root subkeys derived from `User` |
| `mutate()` / `load()` | `lock_store` + `load_local` + `save_local` + `save_local_then_enqueue` | One mutation API for everything |
| Handler registry | `execute_operation` match arm | Dynamic dispatch, extensible |
| `SessionGuard` | Scattered `session::is_current(epoch)` | Opt-in cooperative cancellation |

### Design Principle

**Core features are plugins.** `TotpTokenList`, `ContactList`,
`ConversationIndex` use the same `SyncModel` trait as any third-party
plugin. The framework treats them identically — same storage, same sync,
same mutation path.

**What developers never see:** `RecordKey`, `SharedSecret`, `KeyPair`,
`CompressionDomain`, `reconcile_write`, `sync_manager`, `TableDB` column
indices, `PendingOperation` construction, DHT subkey numbers, AEAD encryption.

**What developers see:** `SyncModel` trait, `mutate()`, `load()`,
`NavEntry`, Dioxus components.

---

## 1. `SyncModel` Trait

Replaces `Packable` + `DhtSyncable` + `DhtSyncableChild` + `impl_dht_syncable!`.

### Trait Definition

```rust
// src/sync/model.rs

/// A model that persists locally and syncs to a child DHT record.
///
/// Implement this trait + derive `Reconcile` + `Hydrate`. The framework
/// provides: local TableDB storage, child DHT record allocation, automerge
/// CRDT sync, zstd compression, AEAD encryption, and queue-based writes.
///
/// Core features (TOTP, Contacts, ConversationIndex) and third-party
/// plugins implement this same trait.
pub trait SyncModel: Default + Reconcile + Hydrate + 'static {
    /// Unique identifier. Core: `"totp"`, `"contacts"`, `"conversations"`.
    /// Plugins: reverse-DNS `"com.example.todos"`.
    const ID: &'static str;

    /// Human-readable name for error messages and debug logging.
    const DISPLAY_NAME: &'static str;

    /// Schema version — bumped when serialization format changes.
    const SCHEMA_VERSION: u32;

    /// Expected number of subkeys in the child DHT record.
    /// Bump to trigger auto-migration via `ensure_child_record`.
    const CHILD_SUBKEYS: u16 = 1;

    /// Subkey index within the child record (almost always 0).
    const SUBKEY: u32 = 0;

    /// Serialize to bytes.
    fn pack(&self) -> Result<Vec<u8>>;

    /// Deserialize from bytes. Returns `(data, schema_version)`.
    fn unpack(bytes: &[u8]) -> Result<(Self, u32)>;
}
```

### What the Framework Derives from `SyncModel`

Given `const ID`, the framework automatically provides:

| Derived value | Formula | Example |
|---|---|---|
| TableDB table name | `"oo_{ID}"` | `"oo_totp"`, `"oo_contacts"`, `"oo_com.example.todos"` |
| `FeatureId` key | `ID` string | `"totp"`, `"com.example.todos"` |
| `OpType` discriminant | `ID` string | matches in handler registry |
| Compression domain | Always `Structured` | — |
| DHT secret source | Always identity password-derived | — |
| DHT record type | Always DFLT child | — |
| TableDB columns | Always 1 | — |

### Removing `FeatureId` Enum

The current `FeatureId` enum (`Totp`, `Contacts`, `Conversations`) becomes
a string. `SyncPointers` already stores `HashMap<FeatureId, ChildPointer>` —
change the key to `Arc<str>`:

```rust
// src/identity/models.rs

/// Pointers to child DHT records (DHT subkey 4).
#[derive(Debug, Clone, Default, PartialEq, Eq, Reconcile, Hydrate)]
pub struct SyncPointers {
    #[autosurgeon(with = "autosurgeon::map_with_parseable_keys")]
    pub pointers: HashMap<Arc<str>, ChildPointer>,
    pub dict_version: u64,
}
```

Existing data is compatible — the `as_str()` values (`"totp"`, `"contacts"`,
`"conversations"`) become the keys directly.

### Removing `OpType` Enum (Core Variants)

Child-record sync ops collapse into a single `OpType::Model(&'static str)`:

```rust
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum OpType {
    // --- Identity root subkeys (not SyncModel — derived from User) ---
    Profile,
    Security,
    ProfileAndSecurity,
    Pointers,
    Keypair,
    // --- System ops ---
    AppState,
    Directory,
    CreateIdentity,
    ReencryptSubkeys,
    DictPublish,
    // --- Conversation SMPL ops (custom, not SyncModel) ---
    ConvFeedSync,
    ConvManifestSync,
    ConvRosterSync,
    ConvKeyRingSync,
    // --- Unified child-record sync (replaces Totp, Chat, ChatContacts) ---
    Model(&'static str),  // SyncModel::ID
}
```

`OpType::Model("totp")` replaces `OpType::Totp`.
`OpType::Model("contacts")` replaces `OpType::ChatContacts`.
`OpType::Model("conversations")` replaces `OpType::Chat`.

Cap'n Proto serialization stores `"model:{id}"` strings for the `Model` variant.

### `Mergeable` Integration

`Mergeable` stays as-is — it's orthogonal to storage. Types that need
cross-device merge implement `Mergeable` (or `MergeableByKey`) alongside
`SyncModel`. The watcher's `pull_and_merge_child` becomes:

```rust
pub async fn pull_and_merge<T: SyncModel + Mergeable>(
    account_id: &str,
    user_key: &RecordKey,
    secret: &SharedSecret,
    keypair: &KeyPair,
) -> Result<bool> {
    let child_key = resolve_child_key(
        user_key.clone(), secret, keypair, T::ID,
    ).await?;
    let remote = sync_model_load_from_dht::<T>(child_key, secret).await?;
    let _guard = lock_store(account_id.as_bytes()).await;
    let mut local = sync_model_load_local::<T>(account_id.as_bytes()).await?;

    if !local.merge(&remote) {
        return Ok(false);
    }

    sync_model_save_local(&local, account_id.as_bytes()).await?;
    Ok(true)
}
```

### Migration from Current Types

| Current | After |
|---|---|
| `impl Packable for TotpTokenList` | Part of `impl SyncModel for TotpTokenList` |
| `impl DhtSyncable for TotpTokenList` (via `impl_dht_syncable!`) | Deleted — framework derives storage from `SyncModel::ID` |
| `impl DhtSyncableChild for TotpTokenList` | Deleted — `SyncModel::CHILD_SUBKEYS` replaces `FEATURE_ID` + `CHILD_SUBKEYS` |
| `impl_dht_syncable!(TotpTokenList { table: "oo_totp", ... })` | Deleted entirely |
| `TotpTokenList::load_local(key)` | `sync_model_load_local::<TotpTokenList>(key)` |
| `totp_list.save_local_then_enqueue(&ctx)` | `mutate::<TotpTokenList>(&ctx, \|list\| { ... })` |

### Example: `TotpTokenList`

**Before** (35 lines of trait impls + macro):
```rust
impl Packable for TotpTokenList { ... }
impl DhtSyncableChild for TotpTokenList {
    const FEATURE_ID: FeatureId = FeatureId::Totp;
    const CHILD_SUBKEYS: u16 = 1;
}
impl_dht_syncable!(TotpTokenList {
    table: "oo_totp", cols: 1, col: 0, subkey: 0,
    domain: CompressionDomain::Structured,
    op_type: OpType::Totp,
    schema_version: 1, type_name: "TotpTokenList",
    pack: pack_totp_list, unpack: unpack_totp_list,
});
```

**After** (1 trait impl):
```rust
impl SyncModel for TotpTokenList {
    const ID: &'static str = "totp";
    const DISPLAY_NAME: &'static str = "TotpTokenList";
    const SCHEMA_VERSION: u32 = 1;

    fn pack(&self) -> Result<Vec<u8>> { pack_totp_list(self) }
    fn unpack(bytes: &[u8]) -> Result<(Self, u32)> { unpack_totp_list(bytes) }
}
```

Everything else (`TABLE`, `TABLE_COLS`, `COL`, `SUBKEY`, `DOMAIN`, `OP_TYPE`,
`FEATURE_ID`, `load_local`, `save_local`, `sync_to_dht`, `load_from_dht`,
`save_local_then_enqueue`, `table()`) is provided generically by the framework.

---

## 2. `IdentitySubkey` Trait

Replaces `DhtSubkey`. Stays separate because identity root subkeys are
fundamentally different from child-record models:

- They derive from `User`, not standalone models
- They write to the identity DFLT record (not a child)
- They don't have local `TableDB` storage (the `User` model owns the data)

```rust
// src/sync/identity_subkey.rs

/// A type written to a fixed subkey on the identity DFLT record.
/// These are projections of `User` state, not standalone models.
pub trait IdentitySubkey: Default + Reconcile + Hydrate + for<'a> From<&'a User> {
    const SUBKEY: u32;

    /// Read from DHT.
    async fn read_from(record_key: RecordKey, secret: &SharedSecret) -> Result<Self> {
        let bytes = sync_manager::read_subkey(
            record_key, Self::SUBKEY, secret, CompressionDomain::Structured,
        ).await?;
        from_automerge(&bytes)
    }

    /// Write to DHT via CRDT reconciliation.
    async fn write_to(
        &self,
        record_key: RecordKey,
        keypair: Option<KeyPair>,
        secret: &SharedSecret,
    ) -> Result<()> {
        store::reconcile_write(
            record_key, keypair, Self::SUBKEY, secret, false, self,
        ).await
    }
}
```

`SyncProfile`, `SyncSecurity`, `SyncAppState`, `SyncPointers` implement
this. No change from the current `DhtSubkey` trait beyond the rename.

---

## 3. Framework Functions (Replace Trait Default Methods)

All storage operations for `SyncModel` types are free functions, not trait
methods. This keeps the trait surface minimal and implementation in one place.

```rust
// src/sync/storage.rs

/// Load a SyncModel from local TableDB. Returns Default if not found.
pub async fn load_local<T: SyncModel>(key: &[u8]) -> Result<T> {
    let table_name = format!("oo_{}", T::ID);
    let table = Table::open(&table_name, 1).await?;
    let Some(bytes) = table.load_opt(0, key).await? else {
        return Ok(T::default());
    };
    let (data, version) = migrate_and_unpack(
        T::DISPLAY_NAME, T::SCHEMA_VERSION, bytes, T::unpack,
    )?;
    if version < T::SCHEMA_VERSION {
        let cleaned = data.pack()?;
        enqueue_stale_rewrite(&table_name, 1, 0, key.to_vec(), cleaned, T::DISPLAY_NAME);
    }
    Ok(data)
}

/// Save a SyncModel to local TableDB.
pub async fn save_local<T: SyncModel>(model: &T, key: &[u8]) -> Result<()> {
    let table_name = format!("oo_{}", T::ID);
    let buf = model.pack()?;
    Table::open(&table_name, 1).await?.store(0, key, &buf).await
}

/// Load from DHT via automerge hydration.
pub async fn load_from_dht<T: SyncModel>(
    record_key: RecordKey,
    secret: &SharedSecret,
) -> Result<T> {
    let bytes = sync_manager::read_subkey(
        record_key, T::SUBKEY, secret, CompressionDomain::Structured,
    ).await?;
    from_automerge(&bytes)
}

/// Sync to DHT via automerge CRDT reconciliation.
pub async fn sync_to_dht<T: SyncModel>(
    model: &T,
    record_key: RecordKey,
    keypair: KeyPair,
    secret: &SharedSecret,
) -> Result<()> {
    store::reconcile_write(
        record_key, Some(keypair), T::SUBKEY, secret, false, model,
    ).await
}

/// Resolve (or create) the child DHT record for a SyncModel.
pub async fn resolve_child_key<T: SyncModel>(
    dht_key: RecordKey,
    secret: &SharedSecret,
    keypair: &KeyPair,
) -> Result<RecordKey> {
    resolve_child_key_by_id(dht_key, secret, keypair, T::ID, T::CHILD_SUBKEYS).await
}
```

---

## 4. `mutate()` — The One Mutation API

Every data mutation — core or plugin — goes through this function.
Replaces all manual `lock_store → load_local → modify → save_local →
enqueue` sequences.

```rust
// src/sync/mutate.rs

/// Result of a mutation closure.
pub struct MutationResult<R = ()> {
    pub value: R,
    pub changed: bool,
}

/// Load, lock, mutate, save, and enqueue a SyncModel — one call.
///
/// The closure receives `&mut T` and returns whether changes were made.
/// If changed, the model is saved locally and a sync op is enqueued.
/// The lock is held for the entire duration — no awaits in the closure.
pub async fn mutate<T: SyncModel, R>(
    ctx: &UserCtx,
    f: impl FnOnce(&mut T) -> Result<MutationResult<R>>,
) -> Result<R> {
    let _guard = lock_store(ctx.storage_key()).await;
    let mut model = load_local::<T>(ctx.storage_key()).await?;
    let outcome = f(&mut model)?;

    if outcome.changed {
        save_local(&model, ctx.storage_key()).await?;
        ctx.enqueue(OpType::Model(T::ID), Vec::<u8>::new()).await?;
    }

    Ok(outcome.value)
}

/// Variant for conversation-scoped data (different lock key and storage).
pub async fn mutate_conv<R>(
    ctx: &UserCtx,
    conv_key: &str,
    f: impl FnOnce(&mut LocalConversation) -> Result<MutationResult<R>>,
    ops: impl FnOnce() -> Vec<(OpType, Option<String>)>,
) -> Result<R> {
    let _guard = lock_store(conv_key.as_bytes()).await;
    let mut conv = local_store::load(conv_key).await?;
    let outcome = f(&mut conv)?;

    if outcome.changed {
        local_store::save(conv_key, &conv).await?;
        for (op_type, target) in ops() {
            let mut op = ctx.new_op(op_type, Vec::<u8>::new());
            op.target_key = target;
            pending_ops::enqueue(op).await?;
        }
        notify_sync();
    }

    Ok(outcome.value)
}

/// Read-only load (no lock needed).
pub async fn load<T: SyncModel>(ctx: &UserCtx) -> Result<T> {
    load_local::<T>(ctx.storage_key()).await
}
```

### Example: Before vs After

**Adding a TOTP token:**

Before:
```rust
let _guard = lock_store(ctx.storage_key()).await;
let mut list = TotpTokenList::load_local(ctx.storage_key()).await?;
list.add_token(token);
list.save_local_then_enqueue(&ctx).await?;
```

After:
```rust
mutate::<TotpTokenList, _>(&ctx, |list| {
    list.add_token(token);
    Ok(MutationResult { value: (), changed: true })
}).await?;
```

**Adding a contact (with validation):**

Before:
```rust
let _guard = lock_store(ctx.username.as_bytes()).await;
let mut contact_list = ContactList::load_local(ctx.storage_key()).await?;
if contact_list.find_by_username(&username).is_some() {
    return Err(ChatInputError::ContactExists);
}
contact_list.add_contact(contact);
contact_list.save_local_then_enqueue(&ctx).await?;
```

After:
```rust
mutate::<ContactList, _>(&ctx, |list| {
    if list.find_by_username(&username).is_some() {
        return Err(ChatInputError::ContactExists.into());
    }
    list.add_contact(contact);
    Ok(MutationResult { value: (), changed: true })
}).await?;
```

**Sending a message (conversation-scoped):**

```rust
mutate_conv(&ctx, conv_key, |conv| {
    let msg = FeedMessage { seq: conv.my_feed_meta.last_seq + 1, /* ... */ };
    conv.as_message_page_mut().add_message(msg);
    conv.my_feed_meta.last_seq += 1;
    Ok(MutationResult { value: (), changed: true })
}, || vec![
    (OpType::ConvFeedSync, Some(conv_key.to_string())),
]).await?;
```

---

## 5. Handler Registry

Dynamic dispatch for sync operations. Core handlers are registered at
startup. New models auto-register their handler via `register_model()`.

### Types

```rust
// src/sync/handler.rs

#[derive(Clone, Copy)]
pub enum CtxRequirement {
    None,
    Identity,
}

pub struct OpExecCtx {
    pub identity: Option<IdentityContext>,
}

impl OpExecCtx {
    pub fn identity(&self) -> Result<&IdentityContext> {
        self.identity.as_ref().context("IdentityContext required")
    }
}

type HandlerFuture<'a> = Pin<Box<dyn Future<Output = Result<()>> + 'a>>;
type HandlerFn = for<'a> fn(&'a PendingOperation, &'a OpExecCtx) -> HandlerFuture<'a>;

pub struct HandlerEntry {
    pub ctx: CtxRequirement,
    pub run: HandlerFn,
}
```

### Registry

```rust
static REGISTRY: OnceLock<RwLock<HashMap<OpType, HandlerEntry>>> = OnceLock::new();

fn registry() -> &'static RwLock<HashMap<OpType, HandlerEntry>> {
    REGISTRY.get_or_init(|| {
        let mut map = HashMap::new();
        // Identity root subkey handlers
        register_identity_handlers(&mut map);
        // Conversation SMPL handlers
        register_conv_handlers(&mut map);
        // System handlers (CreateIdentity, Directory, etc.)
        register_system_handlers(&mut map);
        RwLock::new(map)
    })
}

/// Register a SyncModel — creates the handler automatically.
/// Called by core init and by plugin registration.
pub fn register_model<T: SyncModel + Mergeable>() {
    let entry = HandlerEntry {
        ctx: CtxRequirement::Identity,
        run: |_op, exec_ctx| Box::pin(async move {
            let ctx = exec_ctx.identity()?;
            let model = load_local::<T>(ctx.key_bytes()).await?;
            let child_key = resolve_child_key::<T>(
                ctx.key.clone(), &ctx.secret, &ctx.keypair,
            ).await?;
            sync_to_dht(&model, child_key, ctx.keypair.clone(), &ctx.secret).await
        }),
    };
    let mut map = registry().write().expect("handler registry poisoned");
    map.insert(OpType::Model(T::ID), entry);
}
```

### Dispatch

```rust
pub async fn execute_operation(&self, op: &PendingOperation) -> Result<()> {
    let map = registry().read().expect("handler registry poisoned");
    let entry = map
        .get(&op.op_type)
        .with_context(|| format!("no handler for {:?}", op.op_type))?;
    let ctx_req = entry.ctx;
    let run = entry.run;
    drop(map);

    let exec_ctx = match ctx_req {
        CtxRequirement::None => OpExecCtx { identity: None },
        CtxRequirement::Identity => OpExecCtx {
            identity: Some(IdentityContext::for_user(&op.username).await?),
        },
    };

    run(op, &exec_ctx).await
}
```

### Core Registration at Startup

```rust
// src/sync/init.rs

pub fn init_sync_handlers() {
    // SyncModel types — auto-register via register_model
    register_model::<TotpTokenList>();
    register_model::<ContactList>();
    register_model::<ConversationIndex>();
    // Future plugins call register_model::<TheirType>() here too
}
```

Identity root subkeys and conversation ops use custom `HandlerEntry` values
since they don't fit the `SyncModel` pattern:

```rust
fn register_identity_handlers(map: &mut HashMap<OpType, HandlerEntry>) {
    map.insert(OpType::Profile, HandlerEntry {
        ctx: CtxRequirement::Identity,
        run: |_op, ctx| Box::pin(async move {
            ctx.identity()?.sync_subkey::<SyncProfile>().await
        }),
    });
    // Security, ProfileAndSecurity, Pointers, Keypair, DictPublish
}

fn register_conv_handlers(map: &mut HashMap<OpType, HandlerEntry>) {
    map.insert(OpType::ConvFeedSync, HandlerEntry {
        ctx: CtxRequirement::Identity,
        run: |op, ctx| Box::pin(chat_record::sync_conv_feed(op, ctx.identity()?)),
    });
    // ConvManifestSync, ConvRosterSync, ConvKeyRingSync
}
```

---

## 6. Plugin Registration API

Plugins are just `SyncModel` types with a registration hook for nav/routes.

```rust
// src/plugin/mod.rs

pub struct PluginRegistrar {
    nav_items: Vec<NavEntry>,
}

/// Navigation entry contributed by a plugin.
pub struct NavEntry {
    pub id: &'static str,
    pub icon: &'static str,
    pub label: &'static str,
    pub route: &'static str,
}

impl PluginRegistrar {
    /// Register a syncable model. Auto-creates handler, table, and feature ID.
    pub fn model<T: SyncModel + Mergeable>(&mut self) {
        register_model::<T>();
    }

    /// Register a navigation item for the dock.
    pub fn nav(&mut self, entry: NavEntry) {
        self.nav_items.push(entry);
    }

    /// Finalize — append plugin nav items to the global set.
    pub(crate) fn finalize(self) {
        for nav in self.nav_items {
            append_plugin_nav_item(nav);
        }
    }
}
```

### Plugin Developer Experience

A complete plugin:

```rust
use oo_sdk::{SyncModel, mutate, load, PluginRegistrar, NavEntry, MutationResult};

#[derive(Default, Clone, Reconcile, Hydrate)]
pub struct TodoList {
    pub items: Vec<TodoItem>,
    pub last_updated: u64,
}

#[derive(Clone, Reconcile, Hydrate)]
pub struct TodoItem {
    pub id: String,
    pub text: String,
    pub done: bool,
    pub updated_at: u64,
}

impl SyncModel for TodoList {
    const ID: &'static str = "com.example.todos";
    const DISPLAY_NAME: &'static str = "TodoList";
    const SCHEMA_VERSION: u32 = 1;

    fn pack(&self) -> Result<Vec<u8>> { /* msgpack or capnp */ }
    fn unpack(bytes: &[u8]) -> Result<(Self, u32)> { /* ... */ }
}

impl Mergeable for TodoList { /* ... */ }

pub fn register(r: &mut PluginRegistrar) {
    r.model::<TodoList>();
    r.nav(NavEntry {
        id: "todos",
        icon: "icon-[line-md--check-list-3-twotone]",
        label: "Todos",
        route: "/todos",
    });
}

// UI component — uses the same mutate/load API as core features
#[component]
fn TodoPage() -> Element {
    let ctx = UserCtx::try_current()?;
    let todos = use_resource(move || load::<TodoList>(&ctx));

    rsx! {
        button {
            onclick: move |_| {
                let ctx = ctx.clone();
                spawn(async move {
                    mutate::<TodoList, _>(&ctx, |list| {
                        list.items.push(TodoItem { /* ... */ });
                        Ok(MutationResult { value: (), changed: true })
                    }).await.ok();
                });
            },
            "Add"
        }
    }
}
```

### What Plugins Get

| API | Purpose |
|---|---|
| `SyncModel` trait | Define model (5 constants + pack/unpack) |
| `mutate::<T>(&ctx, f)` | Lock + load + mutate + save + sync |
| `load::<T>(&ctx)` | Read-only access |
| `UserCtx::try_current()` | Login state, username |
| `PluginRegistrar` | Register model, nav, routes |
| Dioxus + Tailwind + DaisyUI | Full UI framework |

### What Plugins Never Touch

| Concept | Why hidden |
|---|---|
| `RecordKey`, `SharedSecret`, `KeyPair` | Framework manages DHT identity |
| `CompressionDomain`, zstd | Always `Structured`, always level 22 |
| `PendingOperation`, `OpType` | `mutate()` handles queuing |
| `lock_store` | `mutate()` handles locking |
| `TableDB` columns, table names | Derived from `SyncModel::ID` |
| DHT subkey numbers, child records | Framework allocates and manages |
| `reconcile_write`, `sync_manager` | Generic handler handles sync |
| AEAD encryption | Always identity-password-derived |

---

## 7. `SessionGuard` + `spawn_session_scoped`

Opt-in cooperative cancellation for session-scoped tasks. Both core features
and plugins use this for background work that should stop on logout.

### Design

```rust
// src/helpers/session.rs (extend existing)

use tokio::sync::watch;

static SESSION_TX: OnceLock<watch::Sender<u64>> = OnceLock::new();

fn session_tx() -> &'static watch::Sender<u64> {
    SESSION_TX.get_or_init(|| watch::channel(0).0)
}

pub fn advance_epoch() -> u64 {
    let next = SESSION_EPOCH.fetch_add(1, Ordering::SeqCst) + 1;
    let _ = session_tx().send(next);
    next
}

/// Cooperative session guard.
#[derive(Clone)]
pub struct SessionGuard {
    epoch: u64,
    rx: watch::Receiver<u64>,
}

impl SessionGuard {
    #[must_use]
    pub fn capture() -> Self {
        Self {
            epoch: current_epoch(),
            rx: session_tx().subscribe(),
        }
    }

    #[must_use]
    pub fn is_current(&self) -> bool {
        *self.rx.borrow() == self.epoch
    }

    /// Execute `f` only if still current. Returns whether it ran.
    pub fn commit(&self, f: impl FnOnce()) -> bool {
        if self.is_current() { f(); true } else { false }
    }

    /// Resolves when the epoch changes. Use with `tokio::select!`.
    pub async fn cancelled(&mut self) {
        while self.is_current() {
            if self.rx.changed().await.is_err() { return; }
        }
    }
}

/// Spawn a task that auto-cancels on session change.
pub fn spawn_session_scoped<F, Fut>(build: F)
where
    F: FnOnce(SessionGuard) -> Fut + 'static,
    Fut: Future<Output = ()> + 'static,
{
    let guard = SessionGuard::capture();
    let mut cancel = guard.clone();
    crate::helpers::spawn(async move {
        tokio::select! {
            () = cancel.cancelled() => {}
            () = build(guard) => {}
        }
    });
}
```

### Migration

All existing `let epoch = session::current_epoch(); ... if !session::is_current(epoch)` 
patterns become `spawn_session_scoped` with `guard.commit()`:

| Current | After |
|---|---|
| `watcher.rs`: 3 scattered `is_current(epoch)` checks | `spawn_session_scoped` + `guard.commit()` |
| `hooks.rs`: epoch capture before async load | `guard.commit()` around signal writes |
| `signal.rs`: epoch check before invite handling | `guard.commit()` |
| `trainer.rs` / `recompression.rs`: epoch in loop | `guard.is_current()` in loop condition |

---

## 8. Conversation Ops — Why They Stay Custom

Conversation sync (SMPL records) does NOT use `SyncModel` because:

| Aspect | SyncModel (DFLT child) | Conversation (SMPL) |
|---|---|---|
| Record type | DFLT, single writer | SMPL, multi-writer |
| Secret source | Password-derived | Per-conversation key from key ring |
| Local storage | Auto `"oo_{ID}"` table | Unified `LocalConversation` in `oo_conversations` |
| Subkey mapping | Fixed (always 0) | Dynamic per member index |
| Target key | Implicit (user's dht_key) | Explicit (`op.target_key`) |
| Write pattern | 1 subkey per sync | Feed writes 2 subkeys in one open/close |

The `ConvSyncCtx` + `conv_sync_preamble` pattern from Phase 2 stays.
Conversation handlers register in the handler registry as custom entries.

A future `SharedModel` trait could emerge if a second multi-writer family
appears — but don't build it until then.

---

## What Gets Deleted

| File/Item | Reason |
|---|---|
| `impl_dht_syncable!` macro | Replaced by `impl SyncModel` |
| `DhtSyncable` trait | Replaced by `SyncModel` + framework functions |
| `DhtSyncableChild` trait | Folded into `SyncModel` |
| `Packable` trait | Folded into `SyncModel` |
| `DhtSubkey` trait | Renamed to `IdentitySubkey` |
| `FeatureId` enum | Replaced by `Arc<str>` / `&'static str` |
| `OpType::Totp`, `OpType::Chat`, `OpType::ChatContacts` | Replaced by `OpType::Model("totp")` etc. |
| `save_local_then_enqueue` | Replaced by `mutate()` |
| All manual `lock_store` + `load_local` + `save_local` sequences | Replaced by `mutate()` |
| `execute_operation` match arm | Replaced by handler registry lookup |

---

## Dependency Graph

```
Phase 1 (independent, parallel):
  ├── SyncModel trait + framework functions
  │     src/sync/model.rs      — trait definition
  │     src/sync/storage.rs    — load_local, save_local, load_from_dht, sync_to_dht
  │
  ├── IdentitySubkey trait (rename DhtSubkey)
  │     src/sync/identity_subkey.rs
  │
  ├── Handler registry
  │     src/sync/handler.rs    — types, registry, dispatch
  │
  ├── mutate() / load()
  │     src/sync/mutate.rs     — mutate, mutate_conv, load
  │
  └── SessionGuard
        src/helpers/session.rs — extend with watch channel

Phase 2 (depends on Phase 1):
  ├── Rewrite TotpTokenList → impl SyncModel
  ├── Rewrite ContactList → impl SyncModel
  ├── Rewrite ConversationIndex → impl SyncModel
  ├── Rewrite all mutation call sites → mutate()
  ├── Replace execute_operation match → registry dispatch
  ├── Replace FeatureId enum → string keys in SyncPointers
  ├── Replace scattered epoch checks → SessionGuard
  └── Delete: impl_dht_syncable!, DhtSyncable, DhtSyncableChild, Packable

Phase 3 (depends on Phase 2):
  └── Plugin registration API
        src/plugin/mod.rs      — PluginRegistrar, NavEntry
        Wire into app init
```

Phase 1 items are independent and can proceed in parallel.
Phase 2 is the bulk rewrite — one type at a time, each self-contained.
Phase 3 is thin — the infrastructure is already plugin-ready from Phase 2.

---

## What NOT to Abstract (Unchanged)

- **Compression as middleware** — `CompressionDomain` selection stays in `store.rs`. `SyncModel` always uses `Structured`. Explicit `Plain` domain for keypair/dict blobs.
- **Store locks inside save** — `mutate()` wraps the lock correctly. No lock inside `save_local`.
- **DHT record schema details** — plugins get DFLT children. SMPL stays core-only.
- **Conversation encryption model** — per-conversation keys, key rings, DH wrapping stay in `chat/`.

---

## Future Signals

| Signal | Action |
|---|---|
| Plugin wants multi-writer records | Design `SharedModel` trait with explicit member management |
| Plugin wants custom encryption | Add optional `SecretSource` to `SyncModel` |
| Plugin wants >1 subkey per child | Add `SUBKEY` customization, extend `CHILD_SUBKEYS` |
| Plugin wants background watchers | Expose `spawn_session_scoped` in SDK |
| Plugin wants ephemeral signaling | Design plugin-scoped `app_message` handler |
| >30 registered models | Consider lazy table init, batch child record creation |
| Models span separate crates | Consider `inventory` for auto-registration |
