# S26: Unified DHT Sync Pipeline

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Unify all DHT sync paths behind `DhtContext` as the single entry point — one pipeline: save local → enqueue → background DHT → DLQ on failure.

**Architecture:** Extend existing `DhtContext` with `persist()` methods. Remove the immediate DHT path (`save_local_then_sync`). Add `ChatMessages` OpType + `target_key` to `PendingOperation` for conversation-specific records. Simplify `sync_queue.rs` drain loop to build `DhtContext` once and dispatch through it. Fix existing bug where chat message fallback incorrectly syncs ConversationIndex instead of messages.

**Tech Stack:** Rust nightly, Dioxus, Veilid DHT, Cap'n Proto (recapn), automerge/autosurgeon CRDTs

---

## File Structure and Ownership Map

| File | Action | Responsibility |
|------|--------|----------------|
| `src/schemas/pending_operation.capnp` | Modify | Add `chatMessages` variant + `targetKey` field |
| `src/models/pending_operation.rs` | Modify | Add `ChatMessages` variant, `target_key` field, update pack/unpack |
| `src/veilid/dht_context.rs` | Modify | Add persist/enqueue methods — the unified public API |
| `src/veilid/sync_queue.rs` | Modify | Single DhtContext, simplified dispatch, ChatMessages handler |
| `src/veilid/dht_sync.rs` | Modify | Accept `&DhtContext` in public functions |
| `src/veilid/dict_sync.rs` | Modify | Accept `&DhtContext` in `publish_to_dht` |
| `src/helpers/sync/store_trait.rs` | Modify | Remove `save_local_then_sync`, add `enqueue_with_target` |
| `src/models/chat/message.rs` | Modify | Change OP_TYPE to ChatMessages, simplify send_and_sync_text |
| `src/models/totp.rs` | Modify | `persist_and_sync` uses DhtContext |
| `src/helpers/chat.rs` | Modify | Use DhtContext.persist() for contacts + conv_index |
| `src/models/user/sync.rs` | Modify | Use DhtContext internally |
| `src/models/user/password.rs` | Modify | Use enqueue_user_sync instead of direct pending_ops |
| `docs/superpowers/reviews/2026-04-02-findings-closure.md` | Modify | Mark S26 as Fixed |

---

### Task 1: Schema + Model — Add ChatMessages OpType and target_key

**Files:**
- Modify: `src/schemas/pending_operation.capnp`
- Modify: `src/models/pending_operation.rs`

- [ ] **Step 1: Add `chatMessages` variant and `targetKey` field to Cap'n Proto schema**

```capnp
enum OpType {
  profile @0;
  security @1;
  profileAndSecurity @2;
  appState @3;
  directory @4;
  totp @5;
  pointers @6;
  chat @7;
  chatContacts @8;
  createIdentity @9;
  keypair @10;
  reencryptSubkeys @11;
  dictPublish @12;
  chatMessages @13;
}

struct PendingOperation {
	schemaVersion @0 :UInt32 = 2;
	id @1 :UInt64;
	username @2 :Text;
	opType @3 :OpType;
	payload @4 :Data;
	createdAt @5 :Int64;
	sequenceNumber @6 :UInt64;
	attempts @7 :UInt32;
	lastError @8 :Text;
	scheduledAt @9 :UInt64;
	targetKey @10 :Text;
}
```

- [ ] **Step 2: Update Rust OpType enum and PendingOperation struct**

In `src/models/pending_operation.rs`:

Add `ChatMessages` variant to OpType:
```rust
pub enum OpType {
    Profile,
    Security,
    ProfileAndSecurity,
    AppState,
    Directory,
    Totp,
    Pointers,
    Chat,
    ChatContacts,
    CreateIdentity,
    Keypair,
    ReencryptSubkeys,
    DictPublish,
    ChatMessages,
}
```

Add `target_key` field to PendingOperation:
```rust
pub struct PendingOperation {
    pub id: u64,
    pub username: Arc<str>,
    pub op_type: OpType,
    pub payload: Bytes,
    pub created_at: i64,
    pub sequence_number: u64,
    pub attempts: u32,
    pub last_error: String,
    pub scheduled_at: u64,
    pub target_key: Option<String>,
}
```

Initialize `target_key: None` in `new()`.

- [ ] **Step 3: Update pack/unpack for target_key**

In `to_bytes()`, after `root.scheduled_at().set(self.scheduled_at)` add:
```rust
if let Some(ref tk) = self.target_key {
    root.target_key().set_str(tk);
}
```

In `from_bytes()`, after `scheduled_at: root.scheduled_at()` add:
```rust
target_key: {
    let tk = root.target_key().get().as_str().unwrap_or_default();
    if tk.is_empty() { None } else { Some(tk.to_string()) }
},
```

- [ ] **Step 4: Update capnp_enum_convert macro call**

```rust
capnp_enum_convert!(OpType => pending_operation_capnp::OpType {
    Profile,
    Security,
    ProfileAndSecurity,
    AppState,
    Directory,
    Totp,
    Pointers,
    Chat,
    ChatContacts,
    CreateIdentity,
    Keypair,
    ReencryptSubkeys,
    DictPublish,
    ChatMessages,
});
```

- [ ] **Step 5: Bump schema version**

```rust
const PENDING_OP_SCHEMA_VERSION: u32 = 2;
```

- [ ] **Step 6: Verify**

Run: `cargo check`
Expected: Clean (or only pre-existing warnings)

- [ ] **Step 7: Commit**

```bash
git add src/schemas/pending_operation.capnp src/models/pending_operation.rs
git commit -m "feat(models): add ChatMessages OpType and target_key to PendingOperation

Co-authored-by: Copilot <223556219+Copilot@users.noreply.github.com>"
```

---

### Task 2: Extend DhtContext — The Unified Sync API

**Files:**
- Modify: `src/veilid/dht_context.rs`
- Modify: `src/helpers/sync/store_trait.rs`

- [ ] **Step 1: Add helper methods and persist API to DhtContext**

Add imports at top of `dht_context.rs`:
```rust
use dioxus::logger::tracing::{debug, warn};

use crate::{
    helpers::sync::store_trait::{DhtSyncable, DhtSyncableChild, DhtSubkey},
    models::pending_operation::{OpType, PendingOperation},
    veilid::{pending_ops, sync_queue},
};
```

Add helper methods to `impl DhtContext`:
```rust
/// Username as string slice.
pub fn username(&self) -> &str {
    self.user.username()
}

/// Username as bytes — the standard local TableDB key.
pub fn key_bytes(&self) -> &[u8] {
    self.user.username().as_bytes()
}
```

Add the unified persist methods:
```rust
/// The primary public write method for all `DhtSyncable` types.
///
/// Pipeline: save local → enqueue for background DHT sync.
/// Uses username bytes as the local storage key.
pub async fn persist<T: DhtSyncable>(&self, data: &T) -> Result<()> {
    data.save_local_then_enqueue(self.key_bytes(), self.username()).await
}

/// Persist with a custom local storage key and DHT target.
///
/// Used for conversation-specific data (e.g. `ChatMessageList`) where
/// the local key and DHT record key differ from the identity record.
pub async fn persist_to<T: DhtSyncable>(
    &self,
    data: &T,
    local_key: &[u8],
    target_key: &str,
) -> Result<()> {
    data.save_local(local_key).await?;
    data.enqueue_with_target(self.username(), target_key).await
}

/// Enqueue a user-level sync operation (profile, security, etc.).
///
/// No data payload — the drain loop loads the latest User from local storage.
pub async fn enqueue_user(&self, op_type: OpType) -> Result<()> {
    if self.user.dht_key().is_empty() {
        return Ok(());
    }
    let seq = pending_ops::next_sequence_number().await?;
    let op = PendingOperation::new(self.username(), op_type, Vec::new(), seq);
    pending_ops::enqueue(op).await?;
    sync_queue::notify_sync();
    Ok(())
}
```

- [ ] **Step 2: Add `enqueue_with_target` to `DhtSyncable` trait**

In `src/helpers/sync/store_trait.rs`, add after `enqueue_sync`:
```rust
/// Enqueue a sync operation with an explicit DHT target key.
///
/// Used when the DHT record key differs from the identity record
/// (e.g. per-conversation chat messages).
async fn enqueue_with_target(&self, username: &str, target_key: &str) -> Result<()> {
    let bytes = self.pack_capnp()?;
    let seq = crate::veilid::pending_ops::next_sequence_number().await?;
    let mut op = PendingOperation::new(username, Self::OP_TYPE, bytes, seq);
    op.target_key = Some(target_key.to_string());
    pending_ops::enqueue(op).await?;
    crate::veilid::sync_queue::notify_sync();
    Ok(())
}
```

- [ ] **Step 3: Remove `save_local_then_sync` from `DhtSyncable` trait**

Delete the entire `save_local_then_sync` method (lines 154-170 of store_trait.rs). Also remove `debug` from imports if no longer used.

Update the trait doc comment to reflect the new API:
```rust
/// A model that can be saved locally (`TableDB`) and synced to DHT via automerge.
///
/// Implementors supply constants plus `pack_capnp` / `unpack_capnp`.
/// All async methods have default implementations.
///
/// **Public API:** Use `DhtContext::persist()` or `DhtContext::persist_to()`
/// instead of calling trait methods directly. The trait methods are internal
/// building blocks used by the sync infrastructure.
```

- [ ] **Step 4: Verify**

Run: `cargo check`
Expected: Errors in `message.rs` where `save_local_then_sync` was called — will fix in Task 4.

- [ ] **Step 5: Commit**

```bash
git add src/veilid/dht_context.rs src/helpers/sync/store_trait.rs
git commit -m "feat(sync): add unified persist API to DhtContext, remove immediate DHT path

Co-authored-by: Copilot <223556219+Copilot@users.noreply.github.com>"
```

---

### Task 3: Simplify sync_queue.rs Drain Loop

**Files:**
- Modify: `src/veilid/sync_queue.rs`

- [ ] **Step 1: Build DhtContext once and dispatch through it**

In `execute_operation`, replace the per-arm `DhtContext::for_user()` calls with a single construction at the top. Add the `ChatMessages` arm.

The new `execute_operation`:
```rust
pub async fn execute_operation(&self, op: &PendingOperation) -> anyhow::Result<()> {
    // Special cases that don't need full DhtContext
    if op.op_type == OpType::AppState {
        return Ok(());
    }

    let ctx = DhtContext::for_user(&op.username).await?;

    match op.op_type {
        OpType::Profile => ctx.sync_subkey::<SyncProfile>().await,
        OpType::Security => ctx.sync_subkey::<SyncSecurity>().await,
        OpType::ProfileAndSecurity => ctx.sync_profile_and_security().await,
        OpType::AppState => unreachable!(),
        OpType::Directory => self.sync_directory(op).await,
        OpType::Pointers => ctx.sync_pointers(&op.payload).await,
        OpType::Totp => ctx.sync_child::<TotpTokenList>().await,
        OpType::Chat => ctx.sync_child::<ConversationIndex>().await,
        OpType::ChatContacts => ctx.sync_child::<ContactList>().await,
        OpType::ChatMessages => ctx.sync_messages(op).await,
        OpType::CreateIdentity => self.create_identity(op).await,
        OpType::Keypair => ctx.write_keypair().await,
        OpType::ReencryptSubkeys => self.reencrypt_subkeys(op, &ctx).await,
        OpType::DictPublish => ctx.publish_dicts().await,
    }
}
```

- [ ] **Step 2: Add drain methods to DhtContext**

In `src/veilid/dht_context.rs`, add the internal drain methods. These are used ONLY by the sync queue:

```rust
/// Sync a `DhtSubkey` type (Profile, Security, AppState) to DHT.
/// Called by the drain loop — not a public API.
pub(crate) async fn sync_subkey<T: DhtSubkey + for<'a> From<&'a User>>(&self) -> Result<()> {
    crate::veilid::dht_sync::sync_subkey::<T>(self.key.clone(), &self.user, &self.secret).await
}

/// Sync profile AND security in parallel.
pub(crate) async fn sync_profile_and_security(&self) -> Result<()> {
    crate::veilid::dht_sync::sync_profile_and_security(
        self.key.clone(), &self.user, &self.secret,
    ).await
}

/// Resolve child record key, load local data, sync to child DHT record.
pub(crate) async fn sync_child<T: DhtSyncableChild>(&self) -> Result<()> {
    let child_key = crate::veilid::dht_sync::resolve_child_key_for::<T>(
        self.key.clone(), &self.secret, &self.keypair,
    ).await?;
    T::load_local(self.key_bytes()).await?
        .sync_to_dht(child_key, self.keypair.clone(), &self.secret).await
}

/// Sync chat messages to a conversation-specific DHT record.
pub(crate) async fn sync_messages(&self, op: &PendingOperation) -> Result<()> {
    use std::str::FromStr;
    let target = op.target_key.as_deref()
        .context("ChatMessages op missing target_key")?;
    let record_key = veilid_core::RecordKey::from_str(target)
        .map_err(|e| anyhow!("Invalid target_key: {e}"))?;
    let messages = crate::models::chat::message::ChatMessageList::load_local(target.as_bytes()).await?;
    messages.sync_to_dht(record_key, self.keypair.clone(), &self.secret).await
}

/// Sync SyncPointers to DHT subkey 4.
pub(crate) async fn sync_pointers(&self, payload: &[u8]) -> Result<()> {
    use crate::helpers::automerge::from_automerge;
    let pointers = from_automerge::<crate::models::sync::SyncPointers>(payload)?;
    let secret = self.secret.clone();
    crate::veilid::sync_manager::with_record(
        self.key.clone(), Some(self.keypair.clone()), |key| async move {
            let existing = crate::veilid::dht_store::load_opt(
                &key, 4, &secret, true, crate::veilid::compression::CompressionDomain::Structured,
            ).await?;
            let bytes = crate::helpers::automerge::reconcile_to_automerge(
                existing.as_deref(), &pointers,
            )?;
            crate::veilid::dht_store::store(
                &key, 4, &bytes, &secret, crate::veilid::compression::CompressionDomain::Structured,
            ).await
        },
    ).await
}

/// Write encrypted keypair blob to DHT subkey 3.
pub(crate) async fn write_keypair(&self) -> Result<()> {
    crate::veilid::dht_sync::write_keypair_blob(&self.key, &self.user).await
}

/// Publish trained dictionaries to DHT.
pub(crate) async fn publish_dicts(&self) -> Result<()> {
    crate::veilid::dict_sync::publish_to_dht(self.key.clone(), self.keypair.clone(), &self.secret).await
}
```

- [ ] **Step 3: Remove now-dead per-arm handler functions from sync_queue.rs**

Delete: `sync_profile`, `sync_security`, `sync_profile_and_security`, `sync_pointers`, `sync_child`, `sync_keypair`, `sync_dict_publish`.

Keep: `sync_directory`, `create_identity`, `reencrypt_subkeys` (these have special logic not easily moved to DhtContext).

Update `reencrypt_subkeys` to accept `&DhtContext` as second param instead of building its own:
```rust
async fn reencrypt_subkeys(&self, op: &PendingOperation, ctx: &DhtContext) -> anyhow::Result<()> {
    // ... existing logic but use ctx.key, ctx.secret, ctx.user instead of rebuilding
}
```

- [ ] **Step 4: Verify**

Run: `cargo check`
Run: `cargo clippy -- -D warnings`
Expected: Clean (or errors in message.rs from removed save_local_then_sync — fixed in Task 4)

- [ ] **Step 5: Commit**

```bash
git add src/veilid/sync_queue.rs src/veilid/dht_context.rs
git commit -m "refactor(sync): simplify drain loop with single DhtContext dispatch

Co-authored-by: Copilot <223556219+Copilot@users.noreply.github.com>"
```

---

### Task 4: Update All Call Sites

**Files:**
- Modify: `src/models/chat/message.rs`
- Modify: `src/models/totp.rs`
- Modify: `src/helpers/chat.rs`

- [ ] **Step 1: Fix ChatMessageList — change OP_TYPE and send_and_sync_text**

In `src/models/chat/message.rs`, change the `impl_dht_syncable!` call to use `ChatMessages`:
```rust
impl_dht_syncable!(ChatMessageList {
    // ... all other fields same ...
    op_type: OpType::ChatMessages,   // was OpType::Chat
    // ...
});
```

Replace `send_and_sync_text` to use the queue pipeline:
```rust
/// Appends a new text message and persists via the sync pipeline.
///
/// Saves locally first (immediate UI update), then enqueues for
/// background DHT sync to the conversation record.
pub async fn send_and_sync_text(
    &mut self,
    conversation_key: &[u8],
    sender: &str,
    content: &str,
) -> Result<ChatMessage> {
    let msg = self.prepare_text_message(sender, content);
    let target = String::from_utf8_lossy(conversation_key).to_string();
    self.save_local(conversation_key).await?;
    self.enqueue_with_target(sender, &target).await?;
    Ok(msg)
}
```

Remove `conv_dht_key: RecordKey`, `keypair: KeyPair`, `secret: &SharedSecret` parameters — they're no longer needed since everything goes through the queue.

- [ ] **Step 2: Update all callers of `send_and_sync_text`**

Search for all callers of `send_and_sync_text` and update to the new 3-parameter signature (removing `conv_dht_key`, `keypair`, `secret` args). The callers should be in `src/components/features/chat/conversation_view.rs` or similar chat components.

- [ ] **Step 3: Fix totp.rs — `persist_and_sync` uses DhtContext**

In `src/models/totp.rs`, update `persist_and_sync`:
```rust
/// Persists changes locally and enqueues for DHT sync.
pub async fn persist_and_sync(&self, username: &str) -> Result<()> {
    self.save_local_then_enqueue(username.as_bytes(), username).await
}
```

This is actually unchanged — it already uses the queue path. Leave as-is. (The method name `persist_and_sync` aligns with the new terminology.)

- [ ] **Step 4: Fix chat.rs — use DhtContext for contact + conversation sync**

In `src/helpers/chat.rs`, the contact-add flow currently does:
1. `contact_list.save_local_then_enqueue(...)` ← already correct (queue path)
2. `conv_index.save_local(...)` then `conv_index.sync_to_dht(...)` ← ad-hoc! Fix this.

Replace the ad-hoc `save_local` + `sync_to_dht` pair (around lines 176-182) with queue-based persist:
```rust
// Replace:
//   conv_index.save_local(current_username.as_bytes()).await?;
//   conv_index.sync_to_dht(conv_child_key, kp.clone(), &secret).await?;
// With:
conv_index
    .save_local_then_enqueue(current_username.as_bytes(), &current_username)
    .await?;
```

This ensures conversation index sync also goes through the queue instead of ad-hoc immediate DHT write.

- [ ] **Step 5: Verify**

Run: `cargo check`
Run: `cargo clippy -- -D warnings`
Expected: Clean

- [ ] **Step 6: Commit**

```bash
git add src/models/chat/message.rs src/models/totp.rs src/helpers/chat.rs
git commit -m "refactor(sync): route all mutations through queue pipeline, fix chat message bug

Fixes bug where ChatMessageList fallback incorrectly synced ConversationIndex.
Now ChatMessages has its own OpType and goes through the queue with target_key.

Co-authored-by: Copilot <223556219+Copilot@users.noreply.github.com>"
```

---

### Task 5: Refactor dht_sync.rs and dict_sync.rs

**Files:**
- Modify: `src/veilid/dht_sync.rs`
- Modify: `src/veilid/dict_sync.rs`

- [ ] **Step 1: Make dht_sync functions accept &DhtContext where beneficial**

The functions `sync_subkey`, `sync_profile`, `sync_security`, `sync_profile_and_security` are called from DhtContext methods now. They can keep their current signatures since DhtContext destructures into the params they need. However, if there's simplification by passing `&DhtContext`, do it.

At minimum, ensure `sync_subkey` is `pub(crate)` not `pub`:
```rust
pub(crate) async fn sync_subkey<T: DhtSubkey + for<'a> From<&'a User>>(
    dht_key: RecordKey,
    user: &User,
    password_secret: &SharedSecret,
) -> Result<()> {
    // ... existing implementation unchanged
}
```

Same for `sync_profile`, `sync_security`, `sync_profile_and_security`, `write_keypair_blob` — make them `pub(crate)`.

- [ ] **Step 2: Update dict_sync::publish_to_dht visibility**

Make `publish_to_dht` `pub(crate)`:
```rust
pub(crate) async fn publish_to_dht(
    dht_key: RecordKey,
    keypair: KeyPair,
    secret: &SharedSecret,
) -> Result<()> {
    // ... existing implementation unchanged
}
```

- [ ] **Step 3: Verify**

Run: `cargo check`
Run: `cargo clippy -- -D warnings`
Expected: Clean

- [ ] **Step 4: Commit**

```bash
git add src/veilid/dht_sync.rs src/veilid/dict_sync.rs
git commit -m "refactor(sync): tighten visibility on internal sync functions

Co-authored-by: Copilot <223556219+Copilot@users.noreply.github.com>"
```

---

### Task 6: Update User Sync Paths

**Files:**
- Modify: `src/models/user/sync.rs`
- Modify: `src/models/user/password.rs`

- [ ] **Step 1: Simplify password.rs — use enqueue_user_sync**

In `src/models/user/password.rs`, replace the direct `pending_ops::enqueue(PendingOperation::new(...))` calls with `enqueue_user_sync`. The password change flow currently manually constructs PendingOperations. Replace with:

```rust
// Replace direct pending_ops::enqueue calls with:
enqueue_user_sync(&user, OpType::Security).await?;
// and
enqueue_user_sync(&user, OpType::Profile).await?;
```

Also add `sync_queue::notify_sync()` after the enqueue calls if not already present.

Remove the direct `pending_ops` import from password.rs if no longer needed.

- [ ] **Step 2: Verify**

Run: `cargo check`
Run: `cargo clippy -- -D warnings`
Expected: Clean

- [ ] **Step 3: Commit**

```bash
git add src/models/user/sync.rs src/models/user/password.rs
git commit -m "refactor(sync): consolidate user sync through enqueue_user_sync

Co-authored-by: Copilot <223556219+Copilot@users.noreply.github.com>"
```

---

### Task 7: Documentation + Final Verification

**Files:**
- Modify: `docs/superpowers/reviews/2026-04-02-findings-closure.md`

- [ ] **Step 1: Update closure ledger — mark S26 as Fixed**

Change S26 status from `Deferred` to `Fixed` with the commit hash from this work.

- [ ] **Step 2: Full verification**

Run: `cargo check`
Run: `cargo clippy -- -D warnings`
Run: `dotenvx run -- ~/.cargo/bin/dx build --platform desktop`
Run: `cargo check --target wasm32-unknown-unknown --no-default-features --features web`

All must pass.

- [ ] **Step 3: Commit**

```bash
git add docs/superpowers/reviews/2026-04-02-findings-closure.md
git commit -m "docs: mark S26 DHT sync abstraction as fixed in closure ledger

Co-authored-by: Copilot <223556219+Copilot@users.noreply.github.com>"
```

---

## Exit Criteria

- All DHT mutations go through `DhtContext::persist()` or `DhtContext::persist_to()`
- No code calls `save_local_then_sync` (method removed)
- Chat messages have their own `OpType::ChatMessages` with `target_key`
- `sync_queue.rs` builds `DhtContext` once per operation (not per-arm)
- `cargo check`, `cargo clippy -- -D warnings`, desktop build, WASM check all pass
- S26 marked Fixed in closure ledger
