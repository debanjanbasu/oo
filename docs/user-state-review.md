# User State — Review & Improvement Opportunities

## Summary

The User state spans `src/models/user/` (8 submodules), `src/helpers/user_ctx.rs`, `src/identity/models.rs`, and `src/identity/context.rs`. The code is well-structured with clear sub-struct decomposition, but there are several patterns not being followed consistently, duplication opportunities, and simplifications available.

---

## Part A: File & Folder Structure Issues

### A1. User Identity Is Split Across Three Disconnected Directories

User-related code lives in three separate directory trees with circular dependencies:

```
src/models/user/          ← User struct, auth, onboarding, password, store
src/identity/             ← SyncProfile/SyncSecurity models, DHT record ops, watcher
src/helpers/user_ctx.rs   ← UserCtx (lightweight snapshot)
src/helpers/session.rs    ← SessionGuard (epoch-based cancellation)
```

**Dependency graph:**
- `identity/context.rs` imports `models::user::User` and `models::user::get_session_crypto`
- `identity/models.rs` imports `models::user::User` (for `From<&User>` impls)
- `identity/record.rs` imports `models::user::User`
- `models/user/pairing.rs` imports `identity::record`, `identity::models`
- `models/user/sync.rs` imports `identity::record`
- `models/user/onboarding.rs` imports `identity` indirectly via sync
- `helpers/user_ctx.rs` imports `models::user::User`

**Problem:** "User" as a domain is shattered. Someone working on user authentication has to understand `models/user/auth.rs` + `models/user/session_crypto.rs` + `helpers/session.rs` + `helpers/crypto/encryption.rs`. Someone adding a syncable user field has to touch `models/user/mod.rs` (Cap'n Proto), `identity/models.rs` (automerge), and `identity/record.rs` (DHT write).

**Opportunity:** Consider a unified `src/user/` (or `src/account/`) domain directory:
```
src/user/
  mod.rs              ← User struct, accessors
  auth.rs             ← signup, login, credential check
  onboarding.rs       ← post-registration flows
  pairing.rs          ← new-device login
  password.rs         ← password change, PIN
  store.rs            ← local TableDB persistence
  session_crypto.rs   ← in-memory session crypto cache
  sync.rs             ← DHT sync orchestration (currently identity/context.rs)
  models.rs           ← SyncProfile, SyncSecurity, etc. (currently identity/models.rs)
  record.rs           ← DHT record CRUD (currently identity/record.rs)
  watcher.rs          ← DHT watch (currently identity/watcher.rs)
  ctx.rs              ← UserCtx (currently helpers/user_ctx.rs)
```

This collapses the three locations into one domain module, following the pattern already established by `src/chat/` (which owns its own models, record ops, watchers, and hooks).

---

### A2. `identity/` Mixes User-Scoped and Cross-Domain Concerns

The `src/identity/` directory currently contains:
- `models.rs` — `SyncProfile`, `SyncSecurity`, `SyncAppState`, `SyncPointers`, `FeatureId`, `ChildPointer`
- `record.rs` — DHT record CRUD for the identity DFLT(16) record
- `context.rs` — `IdentityContext` (bundles user + key + keypair + secret)
- `watcher.rs` — DHT value-change watcher for identity records
- `sync_ops.rs` — `CreateIdentity` handler (presumably)

Some of these are genuinely user-domain (`SyncProfile`, `SyncSecurity`, auth-related DHT record ops). Others are cross-domain infrastructure:
- `FeatureId` — used by TOTP, contacts, conversations (not user-specific)
- `ChildPointer` / `SyncPointers` — registry pattern used by all child records
- `IdentityContext` — used by sync handlers across all domains

**Opportunity:** If consolidating under `src/user/`, keep `FeatureId`, `ChildPointer`, and `SyncPointers` in a shared location (e.g., `src/identity/mod.rs` as a thin registry module, or move to `src/models/`). The user-specific sync models (`SyncProfile`, `SyncSecurity`) move to the user domain.

---

### A3. `helpers/` Violates Its Own Boundary Rules

Per AGENTS.md: *"`src/helpers/` is reserved for cross-domain infrastructure. If a helper is primarily used by one domain, keep or move it to that domain."*

Current violations:
| File | Primary consumer | Should live in |
|------|-----------------|----------------|
| `helpers/user_ctx.rs` | User auth/onboarding flows | `src/user/` (or `models/user/`) |
| `helpers/totp.rs` | TOTP feature only | `src/models/totp.rs` or a `src/totp/` domain |
| `helpers/validation/login_signup.rs` | User auth + auth UI | `src/user/` (shared validation) |
| `helpers/validation/post_register.rs` | Onboarding UI + user model | `src/user/` |
| `helpers/validation/pairing.rs` | Pairing UI + user pairing | `src/user/` |
| `helpers/validation/totp.rs` | TOTP feature only | alongside TOTP domain |
| `helpers/crypto/auth.rs` | User auth flows | `src/user/` |
| `helpers/crypto/pairing.rs` | User pairing flows | `src/user/` |

The `helpers/crypto/encryption.rs` (app pepper, Argon2, AEAD) is genuinely cross-domain — it stays. But `helpers/crypto/auth.rs` and `helpers/crypto/pairing.rs` are user-specific crypto operations that belong with the user domain.

---

### A4. `models/user/` vs `models/` — Inconsistent Domain Organization

The `src/models/` directory mixes:
- `user/` — full domain with 8 submodules (auth, onboarding, pairing, password, session_crypto, store, sync)
- `app_state.rs` — a `CrdtModel` with its own pack/unpack (flat file)
- `totp.rs` — a `CrdtModel` with its own pack/unpack (flat file)
- `pending_operation.rs` — sync infrastructure (not a domain model)

**Problem:** `models/user/` behaves like a full domain module (auth logic, crypto, persistence), not just a data model. Meanwhile `app_state.rs` and `totp.rs` are true data models that just define structs + serialization. This mismatch makes `models/` confusing — is it "data models" or "domain modules"?

**Opportunity:** Either:
1. **Promote user to a top-level domain** (`src/user/`), matching `src/chat/`, `src/sync/`, `src/compression/`
2. **Or** keep `models/user/` but acknowledge it's a domain, and rename `models/` to clarify (though this is more disruptive)

Option 1 is cleaner and matches the existing pattern where `src/chat/` owns its models, records, hooks, and watchers rather than putting them in `models/chat/`.

---

### A5. `helpers/crypto/` Naming Collision with `models/user/session_crypto.rs`

Two unrelated modules with "crypto" in the name:
- `helpers/crypto/encryption.rs` — AEAD primitives, Argon2, app pepper
- `models/user/session_crypto.rs` — in-memory `SessionCrypto` cache (keypair + DHT secret per user session)

And `models/user/password.rs` contains password hashing + PIN hashing that semantically belongs with crypto operations.

**Opportunity:** If moving to `src/user/`, group crypto-adjacent operations under `src/user/crypto/` or keep them flat but use clearer naming (`session_cache.rs` instead of `session_crypto.rs`).

---

### A6. Re-export Shims in `helpers/mod.rs` Hide True Locations

```rust
// Re-exports to preserve existing import paths
pub use crypto::{auth, biometric, encryption, pairing};
pub use platform::{deep_link, qr, qr_scanner, share};
pub use validation::{login_signup, post_register};
```

Callers write `use crate::helpers::login_signup::validate_password` which looks like `login_signup` is a top-level helper module, but it's actually `helpers/validation/login_signup.rs`. This obscures the real module tree and makes refactoring harder.

**Opportunity:** Remove re-export shims. Update import sites to use the real paths (`helpers::validation::login_signup`, `helpers::crypto::encryption`). This is a one-time migration that makes the codebase more navigable.

---

### A7. Comparison: `chat/` Gets It Right

The `src/chat/` domain is a good model for what `user/` should look like:
```
src/chat/
  mod.rs, contact.rs, conversation.rs  ← domain models
  record.rs                            ← DHT record CRUD
  watcher.rs                           ← DHT watch lifecycle
  hooks.rs                             ← Dioxus composition hooks
  signal.rs                            ← peer signaling
  local_store.rs                       ← local persistence
  manifest.rs, feed.rs                 ← sub-models
  invite.rs                            ← feature flows
```

Everything chat-related lives under `src/chat/`. It doesn't scatter its models across `models/chat/`, its watchers in `helpers/chat_watcher.rs`, and its validation in `helpers/validation/chat.rs`. The user domain should follow this same principle.

---

### Structure Issue Priority

| # | Issue | Impact | Effort |
|---|-------|--------|--------|
| A1 | User domain split across 3 dirs | High — cognitive load, onboarding | High |
| A3 | helpers/ boundary violations | Medium — rule drift | Medium |
| A4 | models/user/ is a domain, not a model | Medium — misleading structure | Medium (part of A1) |
| A2 | identity/ mixes user + cross-domain | Medium — unclear ownership | Medium (part of A1) |
| A6 | Re-export shims hide real paths | Low — navigation friction | Low |
| A5 | Crypto naming collision | Low — confusion risk | Low |
| A7 | (Reference pattern — no action) | — | — |

**Recommended approach:** Tackle A1+A2+A3+A4 together as a single domain consolidation refactor, using `src/chat/` as the template. This is a big move but has multiplicative benefits for every future user-domain change.

---

## Part B: Code-Level Issues

## 1. Repeated Load → Mutate → Store → Enqueue Pattern (No Locking)

**Files:** `onboarding.rs`, `password.rs`, `auth.rs`

Every mutation follows the same dance:
```rust
let mut user = require_user(username).await?;
user.some_field = new_value;
store_user(&user).await?;
UserCtx::from_user(&user).enqueue_if_identity(OpType::Foo, Vec::<u8>::new()).await?;
```

This pattern appears in `update_onboarding`, `update_security`, `update_dob`, `change_password` — but crucially **without locking**. The `sync/mutate.rs` module already provides `mutate()` with `lock_store` for `CrdtModel`, but `User` doesn't use it because `User` isn't a `CrdtModel` — it has its own bespoke Cap'n Proto store keyed by username.

**Opportunity:** Extract a `mutate_user(username, |user| { ... })` helper that handles `require_user` → lock → mutate → `store_user` → return, mirroring the `sync::mutate::mutate()` pattern. This eliminates the duplication across 4+ call sites and adds the missing concurrency safety.

---

## 2. Dual Existence of User Data Representations

**Issue:** There are two parallel representations of user profile/security data:

| Layer | Profile | Security |
|-------|---------|----------|
| Local storage | `User.profile` (Cap'n Proto) | `User.security` (Cap'n Proto) |
| DHT sync | `SyncProfile` (automerge) | `SyncSecurity` (automerge) |

Each `SyncProfile`/`SyncSecurity` has a `From<&User>` impl that copies fields. This is architecturally necessary (autosurgeon requires `String`, local uses `Arc<str>`), but the conversion is scattered — sometimes done inline in `IdentityContext::sync_subkey`, sometimes in `identity::record::create_identity_record`.

**Opportunity:** The `From<&User>` impls are clean, but document this as an explicit architectural decision. No consolidation needed, but the pattern should be consistently used everywhere rather than manually constructing `SyncProfile { username: user.username().to_string(), ... }`.

---

## 3. Keypair Encryption/Decryption Is Duplicated

**Files:** `auth.rs::signup()`, `pairing.rs::build_local_user()`, `password.rs::change_password()`

All three perform the same sequence:
```rust
crypto!(crypto);
let nonce = crypto.random_nonce();
let mut plaintext_bytes = keypair.to_string().into_bytes();
let keypair_encrypted = crypto.encrypt_aead(&plaintext_bytes, &nonce, &dht_secret, None)?;
plaintext_bytes.zeroize();
```

Decryption has its own shared helper (`decrypt_keypair` in `auth.rs`), but encryption does not.

**Opportunity:** Extract `encrypt_keypair(keypair: &KeyPair, secret: &SharedSecret) -> Result<EncryptedKeypair>` to sit next to `decrypt_keypair`. Three call sites become one-liners.

---

## 4. `User` Construction Boilerplate

**Files:** `auth.rs::signup()`, `pairing.rs::build_local_user()`

Both construct `User { identity: UserIdentity { ... }, encrypted_keypair: EncryptedKeypair { ... }, ... }` with nearly identical struct literal code (~15 lines each). The only differences are:
- `signup`: empty `dht_key`, no sync_pointers
- `pairing`: populated from DHT sync data

**Opportunity:** Add a `User::builder()` or a `User::new(identity, keypair, profile, security)` associated function. Not a full builder pattern — just reduce the 15-line struct literal to a single call.

---

## 5. `UserCtx::from_user(&user).enqueue_if_identity(...)` Is Ceremony

**Files:** `onboarding.rs` (3×), `password.rs` (2×)

Every mutation creates a throwaway `UserCtx` just to call `enqueue_if_identity`. The `UserCtx` clones three `Arc<str>` fields and an `Option<KeyPair>` — wasteful when you already have `&User`.

**Opportunity:** Add `User::enqueue_if_identity()` directly on `User`, delegating to the existing `UserCtx` logic internally but avoiding the clone ceremony at call sites. Alternatively, make `enqueue_if_identity` a free function taking `&User`.

---

## 6. `store_user` Should Live in `store.rs`, Not `mod.rs`

**Current:** `store_user` is defined as a private function at the bottom of `mod.rs`:
```rust
async fn store_user(user: &User) -> Result<()> {
    store::store_user_bytes(user.username(), &user.to_packed_capnp()?).await
}
```

**Opportunity:** Move to `store.rs` alongside `store_user_bytes`, `load_user_bytes_opt`, etc. This keeps all persistence in one module and makes `store_user` available to all submodules via `store::store_user()` instead of `super::store_user`.

---

## 7. `store.rs` — Repeated `Table::open` Calls

Every store function calls `users_table().await?` or `session_table().await?`, which each call `Table::open(name, cols)`. While `Table::open` uses handle caching internally, the repeated `.await?` adds unnecessary async overhead per operation.

**Opportunity:** If `Table` is cheaply cloneable or `Table::open` is truly cached, this is fine. But if not, consider caching the `Table` handle in a `OnceLock` or `OnceCell` at module level — same pattern as `session_crypto_map()`.

---

## 8. `UserSecurity.pin_hash` Is `String` — Inconsistent with Arc Pattern

`UserIdentity` fields (`username`, `dht_key`, `account_id`) are `Arc<str>` for cheap cloning. But `UserSecurity.pin_hash` is plain `String`. The pin_hash is cloned in `From<&User> for SyncSecurity` and during auth flows.

**Opportunity:** Low priority — `pin_hash` is mutated more often (onboarding, password change) and isn't used as a map key, so `String` is actually appropriate here. No change needed, but document the rationale.

---

## 9. `Bytes` for Nonce Is Over-Engineered

`EncryptedKeypair.nonce` is `Bytes` (reference-counted, zero-copy). But nonces are always 24 bytes — the `Bytes` overhead (vtable + atomic refcount) exceeds the payload. The nonce is created via `nonce.bytes()` which returns a fixed-size array converted to `Bytes`.

**Opportunity:** Use `[u8; 24]` (or the Veilid `Nonce` type directly) instead of `Bytes` for nonce. Keep `Bytes` for ciphertext where the size varies.

---

## 10. `update_biometrics` Is a Degenerate Wrapper

```rust
pub async fn update_biometrics(username: &str, biometrics_enabled: bool) -> Result<User> {
    update_security(username, "", biometrics_enabled).await
}
```

This passes empty string for PIN, which triggers special logic in `update_security` to skip PIN hashing. The empty-string-as-sentinel pattern is fragile.

**Opportunity:** Use `Option<&str>` for the PIN parameter in `update_security`. Then `update_biometrics` calls `update_security(username, None, biometrics_enabled)`.

---

## 11. `IdentityContext::for_user` Re-derives What `UserCtx` Already Has

`IdentityContext::for_user(username)` loads the user, parses the DHT key, resolves session crypto — all things that are already available if the caller has a `UserCtx` or `User`.

**Opportunity:** Add `IdentityContext::from_user_ctx(ctx: &UserCtx)` or `from_user(user: &User)` to avoid the redundant load. The `for_user(username)` variant can remain for cases where only a username is available (e.g., background sync).

---

## 12. `SessionCrypto` — No `Clone`, Manual Field-by-Field Copy

`SessionCrypto` intentionally doesn't derive `Clone` for security, but `get_session_crypto()` manually clones each field:
```rust
let keypair = session.keypair.clone();
let dht_secret = session.dht_secret.clone();
Some(SessionCrypto { keypair, dht_secret })
```

This is fine for security (zeroize-on-drop), but the manual copy is fragile if fields are added.

**Opportunity:** Add a private `SessionCrypto::snapshot(&self) -> Self` method so the copy logic lives next to the struct definition. If a field is added, the compiler forces an update.

---

## 13. Missing Pattern: `User` Doesn't Participate in `CrdtModel`

The `CrdtModel` trait provides a unified mutation/sync pipeline for `TotpTokenList`, `ContactList`, `ConversationIndex`, `AppState`. But `User` has its own completely separate persistence path (Cap'n Proto in `oo_users` table, username-keyed) and sync path (manual `OpType` enqueue).

This is architecturally intentional — `User` predates the `CrdtModel` system and has unique requirements (AEAD-encrypted keypair, multi-device pairing). But it means `User` mutations don't benefit from:
- Automatic locking (`lock_store`)
- Dual-format storage (snapshot + automerge)
- Unified `mutate()` API

**Opportunity:** Not a full migration, but extract the load→lock→mutate→store pattern into a `mutate_user()` helper (see item 1). This gives User mutations the same safety guarantees without requiring full `CrdtModel` compliance.

---

## Priority Matrix

| # | Issue | Priority | Status |
|---|-------|----------|--------|
| A1–A4 | Domain consolidation into `src/user/` | High | ✅ Done |
| A5 | Crypto naming collision | Low | ✅ Resolved by move |
| A6 | Re-export shims cleaned | Low | ✅ Done |
| 1 | `mutate_user` helper (locking + dedup) | **P0** | ✅ Done — `mutate_user()` in `mod.rs`, used by `update_security`, `update_dob` |
| 3 | `encrypt_keypair` extraction | **P1** | ✅ Done — 3 call sites → 1 helper |
| 5 | `User::enqueue_if_identity` | **P1** | ✅ Done — method on `User`, 4 sites simplified |
| 4 | `User::new()` construction helper | **P1** | ✅ Done — eliminates duplicate struct literals |
| 6 | Move `store_user` to `store.rs` | **P2** | ✅ Done |
| 10 | `Option<&str>` for PIN | **P2** | ✅ Done — `update_security(pin: Option<&str>)` |
| 11 | `IdentityContext::from_user` | **P2** | ✅ Done — `for_user` delegates to it |
| 12 | `SessionCrypto::snapshot()` | **P3** | ✅ Done |
| 9 | Nonce as `[u8; NONCE_LEN]` | **P3** | ✅ Done — `Bytes` → `[u8; 24]` |
| 2 | Document dual-representation | **P3** | ✅ Done — module doc in `user/mod.rs` |
| 7 | Cache `Table` handles | **P3** | ⏭️ Already cached (`TABLE_CACHE: DashMap`) |
| 8 | `pin_hash` as `String` | Skip | ⏭️ Correct as-is |
| 13 | User ↔ CrdtModel gap | Document | ✅ Done — module doc in `user/mod.rs` |
