# Schema Versioning Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Wire the migration registry to all Cap'n Proto-serialized models so schema upgrades work end-to-end, eliminating dead code warnings.

**Architecture:** Add a version header (4-byte LE u32) to all packed Cap'n Proto data. On write, prepend version. On read, pass through `migrate_to_current` which strips old headers, applies migration chain, and returns current-version bytes. `register_migrations` gets called at startup.

**Tech Stack:** Cap'n Proto (recapn), `Migratable` trait, `MIGRATION_REGISTRY`

**Spec:** `docs/superpowers/specs/2026-03-24-reactive-ui-performance-upgrade-design.md`

---

## How Versioning Works

All Cap'n Proto data stored in TableDB is currently raw packed bytes. The `Migratable` trait adds a 4-byte prefix:

```
[version: u32 LE][packed_capnp_bytes]
```

On **write** (`serialize`): prepend version header
On **read** (`deserialize`): read version header, run migration chain if needed, strip header, deserialize

The `migrate_to_current` function:
1. Reads first 4 bytes as version
2. If version == current → return as-is
3. If version < current → walk migration chain, return migrated bytes
4. If version > current → error (future version)

When `register_migrations` is empty (no type bumps yet), `migrate_to_current` still works — it just returns data as-is when version matches.

---

## File Structure

### Modified Files
| File | Changes |
|------|---------|
| `src/helpers/migration.rs` | Call `register_migrations` at startup, clean up |
| `src/helpers/sync/store_trait.rs` | Wire `Migratable` into `load_local`/`save_local` |
| `src/models/user/mod.rs` | Add version to pack/unpack |
| `src/models/totp.rs` | Add version to pack/unpack |
| `src/models/app_state.rs` | Add version to pack/unpack |
| `src/models/chat/contact.rs` | Add version to pack/unpack |
| `src/models/chat/conversation.rs` | Add version to pack/unpack |
| `src/models/chat/message.rs` | Add version to pack/unpack |
| `src/models/pending_operation.rs` | Add version to pack/unpack |

---

## Task 1: Wire Migration Registry Startup

**Files:**
- Modify: `src/helpers/migration.rs`

**What:** Ensure `MIGRATION_REGISTRY` is initialized at app startup via `register_migrations`. Add the "User" and "PendingOperation" types to the registry so they have correct `current_version` tracking.

- [ ] **Step 1: Register current versions in `register_migrations`**

```rust
const fn register_migrations(registry: &mut MigrationRegistry) {
    registry.set_current_version("User", 1);
    registry.set_current_version("TotpTokenList", 1);
    registry.set_current_version("AppState", 1);
    registry.set_current_version("ContactList", 1);
    registry.set_current_version("ConversationIndex", 1);
    registry.set_current_version("ChatMessageList", 1);
    registry.set_current_version("PendingOperation", 1);
}
```

- [ ] **Step 2: Build and verify**
Run: `cargo check`
Expected: Many dead_code warnings should disappear (since registry is now "used" via `set_current_version`)

- [ ] **Step 3: Commit**
```bash
git add src/helpers/migration.rs
git commit -m "feat: register current schema versions at startup"
```

---

## Task 2: Add Version Header to User Model

**Files:**
- Modify: `src/models/user/mod.rs`

**What:** Wrap `to_packed_capnp` output with version header. Wire `from_packed_capnp` through `MIGRATION_REGISTRY.migrate_to_current`.

- [ ] **Step 1: Import migration registry**

```rust
use crate::helpers::migration::MIGRATION_REGISTRY;
```

- [ ] **Step 2: Update `to_packed_capnp` to add version header**

```rust
pub fn to_packed_capnp(&self) -> Result<Vec<u8>> {
    use crate::helpers::migration::Migratable;
    let payload = pack::<user_capnp::User>(|mut root| {
        // ... existing builder code ...
    })?;
    // Prepend version header
    let mut result = 1u32.to_le_bytes().to_vec();
    result.extend(payload);
    Ok(result)
}
```

- [ ] **Step 3: Update `from_packed_capnp` to run migrations**

```rust
pub fn from_packed_capnp(bytes: &[u8]) -> Result<Self> {
    // Run migration chain
    let (migrated, _) = MIGRATION_REGISTRY.migrate_to_current("User", bytes)?;
    // Strip version header (first 4 bytes)
    let payload = &migrated[4..];
    // Deserialize current version
    unpack::<user_capnp::User, _>(payload, |root| {
        // ... existing reader code ...
    })
}
```

- [ ] **Step 4: Build and verify**
Run: `cargo check`
Expected: No errors (some warnings may persist)

- [ ] **Step 5: Commit**
```bash
git add src/models/user/mod.rs
git commit -m "feat: add version header to User Cap'n Proto serialization"
```

---

## Task 3: Add Version Header to TOTP Model

**Files:**
- Modify: `src/models/totp.rs`

- [ ] **Step 1: Update `pack_totp_list`**

```rust
pub fn pack_totp_list(list: &TotpTokenList) -> Result<Vec<u8>> {
    let payload = pack::<totp_capnp::TotpTokenList>(|mut root| {
        // ... existing builder code ...
    })?;
    let mut result = 1u32.to_le_bytes().to_vec();
    result.extend(payload);
    Ok(result)
}
```

- [ ] **Step 2: Update `unpack_totp_list`**

```rust
pub fn unpack_totp_list(bytes: &[u8]) -> Result<TotpTokenList> {
    let (migrated, _) = MIGRATION_REGISTRY.migrate_to_current("TotpTokenList", bytes)?;
    let payload = &migrated[4..];
    unpack::<totp_capnp::TotpTokenList, _>(payload, |root| {
        // ... existing reader code ...
    })
}
```

- [ ] **Step 3: Add import**
```rust
use crate::helpers::migration::MIGRATION_REGISTRY;
```

- [ ] **Step 4: Build and verify**
Run: `cargo check`
Expected: No errors

- [ ] **Step 5: Commit**
```bash
git add src/models/totp.rs
git commit -m "feat: add version header to TotpTokenList Cap'n Proto serialization"
```

---

## Task 4: Add Version Header to AppState Model

**Files:**
- Modify: `src/models/app_state.rs`

- [ ] **Step 1: Update `to_capnp` to add version header**

```rust
pub fn to_capnp(&self) -> Result<Vec<u8>> {
    let payload = pack::<app_state_capnp::AppState>(|mut root| {
        // ... existing builder code ...
    })?;
    let mut result = 1u32.to_le_bytes().to_vec();
    result.extend(payload);
    Ok(result)
}
```

- [ ] **Step 2: Update `hydrate` to run migrations**

In the `hydrate` function, after loading bytes from TableDB:

```rust
let (migrated, _) = MIGRATION_REGISTRY.migrate_to_current("AppState", bytes)?;
let payload = &migrated[4..];
// Then pass payload to unpack instead of bytes
```

- [ ] **Step 3: Add import**
```rust
use crate::helpers::migration::MIGRATION_REGISTRY;
```

- [ ] **Step 4: Build and verify**
Run: `cargo check`
Expected: No errors

- [ ] **Step 5: Commit**
```bash
git add src/models/app_state.rs
git commit -m "feat: add version header to AppState Cap'n Proto serialization"
```

---

## Task 5: Add Version Header to ContactList Model

**Files:**
- Modify: `src/models/chat/contact.rs`

- [ ] **Step 1: Update `pack_contact_list`**

```rust
pub fn pack_contact_list(list: &ContactList) -> Result<Vec<u8>> {
    let payload = pack::<chat_capnp::ChatContactList>(|mut root| {
        // ... existing builder code ...
    })?;
    let mut result = 1u32.to_le_bytes().to_vec();
    result.extend(payload);
    Ok(result)
}
```

- [ ] **Step 2: Update `unpack_contact_list`**

```rust
pub fn unpack_contact_list(bytes: &[u8]) -> Result<ContactList> {
    let (migrated, _) = MIGRATION_REGISTRY.migrate_to_current("ContactList", bytes)?;
    let payload = &migrated[4..];
    unpack::<chat_capnp::ChatContactList, _>(payload, |root| {
        // ... existing reader code ...
    })
}
```

- [ ] **Step 3: Add import**
```rust
use crate::helpers::migration::MIGRATION_REGISTRY;
```

- [ ] **Step 4: Build and verify**
Run: `cargo check`
Expected: No errors

- [ ] **Step 5: Commit**
```bash
git add src/models/chat/contact.rs
git commit -m "feat: add version header to ContactList Cap'n Proto serialization"
```

---

## Task 6: Add Version Header to ConversationIndex Model

**Files:**
- Modify: `src/models/chat/conversation.rs`

- [ ] **Step 1: Update `pack_conversation_index`**

```rust
pub fn pack_conversation_index(idx: &ConversationIndex) -> Result<Vec<u8>> {
    let payload = pack::<chat_capnp::ConversationIndex>(|mut root| {
        // ... existing builder code ...
    })?;
    let mut result = 1u32.to_le_bytes().to_vec();
    result.extend(payload);
    Ok(result)
}
```

- [ ] **Step 2: Update `unpack_conversation_index`**

```rust
pub fn unpack_conversation_index(bytes: &[u8]) -> Result<ConversationIndex> {
    let (migrated, _) = MIGRATION_REGISTRY.migrate_to_current("ConversationIndex", bytes)?;
    let payload = &migrated[4..];
    unpack::<chat_capnp::ConversationIndex, _>(payload, |root| {
        // ... existing reader code ...
    })
}
```

- [ ] **Step 3: Add import**
```rust
use crate::helpers::migration::MIGRATION_REGISTRY;
```

- [ ] **Step 4: Build and verify**
Run: `cargo check`
Expected: No errors

- [ ] **Step 5: Commit**
```bash
git add src/models/chat/conversation.rs
git commit -m "feat: add version header to ConversationIndex Cap'n Proto serialization"
```

---

## Task 7: Add Version Header to ChatMessageList Model

**Files:**
- Modify: `src/models/chat/message.rs`

- [ ] **Step 1: Update `pack_message_list`**

```rust
pub fn pack_message_list(list: &ChatMessageList) -> Result<Vec<u8>> {
    let payload = pack::<chat_capnp::ChatMessageList>(|mut root| {
        // ... existing builder code ...
    })?;
    let mut result = 1u32.to_le_bytes().to_vec();
    result.extend(payload);
    Ok(result)
}
```

- [ ] **Step 2: Update `unpack_message_list`**

```rust
pub fn unpack_message_list(bytes: &[u8]) -> Result<ChatMessageList> {
    let (migrated, _) = MIGRATION_REGISTRY.migrate_to_current("ChatMessageList", bytes)?;
    let payload = &migrated[4..];
    unpack::<chat_capnp::ChatMessageList, _>(payload, |root| {
        // ... existing reader code ...
    })
}
```

- [ ] **Step 3: Add import**
```rust
use crate::helpers::migration::MIGRATION_REGISTRY;
```

- [ ] **Step 4: Build and verify**
Run: `cargo check`
Expected: No errors

- [ ] **Step 5: Commit**
```bash
git add src/models/chat/message.rs
git commit -m "feat: add version header to ChatMessageList Cap'n Proto serialization"
```

---

## Task 8: Add Version Header to PendingOperation Model

**Files:**
- Modify: `src/models/pending_operation.rs`

- [ ] **Step 1: Update `to_bytes`**

```rust
pub fn to_bytes(&self) -> Result<Vec<u8>> {
    let payload = pack::<pending_operation_capnp::PendingOperation>(|mut root| {
        // ... existing builder code ...
    })?;
    let mut result = 1u32.to_le_bytes().to_vec();
    result.extend(payload);
    Ok(result)
}
```

- [ ] **Step 2: Update `from_bytes`**

```rust
pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
    let (migrated, _) = MIGRATION_REGISTRY.migrate_to_current("PendingOperation", bytes)?;
    let payload = &migrated[4..];
    unpack::<pending_operation_capnp::PendingOperation, _>(payload, |root| {
        // ... existing reader code ...
    })
}
```

- [ ] **Step 3: Add import**
```rust
use crate::helpers::migration::MIGRATION_REGISTRY;
```

- [ ] **Step 4: Build and verify**
Run: `cargo check`
Expected: No errors, warnings cleaned up

- [ ] **Step 5: Commit**
```bash
git add src/models/pending_operation.rs
git commit -m "feat: add version header to PendingOperation Cap'n Proto serialization"
```

---

## Task 9: Verify and Clean Up

- [ ] **Step 1: Run cargo check**
Run: `cargo check 2>&1 | grep "warning:" | sort -u`
Expected: Only Veilid `-Ctarget-feature` warnings, no dead_code warnings

- [ ] **Step 2: Run cargo clippy**
Run: `cargo clippy 2>&1 | grep "warning:" | sort -u`
Expected: No new warnings

- [ ] **Step 3: Commit any final cleanup**
```bash
git add -A
git commit -m "chore: verify schema versioning wired end-to-end"
```

---

## Summary

| Task | Model | Type Name | Files |
|------|-------|-----------|-------|
| 1 | Registry startup | — | `migration.rs` |
| 2 | User | `"User"` | `user/mod.rs` |
| 3 | TotpTokenList | `"TotpTokenList"` | `totp.rs` |
| 4 | AppState | `"AppState"` | `app_state.rs` |
| 5 | ContactList | `"ContactList"` | `chat/contact.rs` |
| 6 | ConversationIndex | `"ConversationIndex"` | `chat/conversation.rs` |
| 7 | ChatMessageList | `"ChatMessageList"` | `chat/message.rs` |
| 8 | PendingOperation | `"PendingOperation"` | `pending_operation.rs` |
| 9 | Verify | — | — |

Total: 9 tasks, all v1 — no migrations to register yet, just wiring.
