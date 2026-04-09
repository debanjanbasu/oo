# User State — Security & Bug Review

## Severity Levels

- 🔴 **Critical** — Cryptographic flaw, authentication bypass, or secret exposure
- 🟠 **High** — Exploitable under realistic conditions
- 🟡 **Medium** — Defense-in-depth gap or correctness bug with security implications
- 🔵 **Low** — Hardening opportunity or information leakage

---

## 🔴 S1. `verify_password` has session-establishing side effects

**File:** `user/auth.rs:67-69`

```rust
pub async fn verify_password(username: &str, password: &str) -> Result<bool> {
    let password_hash = Zeroizing::new(hash_password_with_pepper(password).await?);
    map_login_to_bool(try_login(username, password_hash.as_bytes(), None).await)
}
```

`try_login` → `do_login` → `set_session_crypto(...)` at line 244. This means `verify_password` — which is documented as a read-only check — **silently installs session crypto** as a side effect. The decrypted keypair and DHT secret are cached in `SESSION_CRYPTO` even though the caller only wanted a bool.

**Impact:** Any code path that calls `verify_password` (password change confirmation, settings flows) unintentionally replaces or establishes session crypto, potentially before second-factor is complete.

**Fix:** Split `do_login` into `verify_credentials` (pure check, no side effects) and `establish_session` (writes session crypto). Make `verify_password` use the former.

---

## 🔴 S2. Session crypto established before second-factor (PIN/biometric)

**Files:** `user/auth.rs:244`, `user/crypto.rs::admit_user`

The login flow is:
1. `check_credentials` → `do_login` → `set_session_crypto(keypair, dht_secret)` ✅ secrets installed
2. Return `AuthOutcome::Authenticated(user)` to component
3. Component calls `admit_user(user)` → checks biometric → if fails, enters PIN gate
4. PIN verified → `finalize_admission`

Between steps 1 and 4, **decrypted key material is live in `SESSION_CRYPTO`** even though the user hasn't passed second-factor. The PIN gate is a UI-only barrier — any async task or background sync that calls `get_session_crypto()` during this window has full access to the keypair.

**Fix:** Hold the decrypted `(KeyPair, SharedSecret)` in a temporary `PendingAuth` struct. Only call `set_session_crypto` inside `finalize_admission` after PIN/biometric succeeds.

---

## 🔴 S3. `remember_me` stores password-equivalent material

**File:** `user/store.rs`, `user/auth.rs:50-51`

```rust
store::store_password_hash(username, password_hash.as_bytes()).await?;
```

The stored "password hash" is `hash_password_with_pepper(password)` — an Argon2 output. This same value is used directly in `do_login` to derive the AEAD decryption secret:

```rust
let shared_secret = crypto.derive_shared_secret(password_hash, pepper)?;
```

This means **anyone who reads the TableDB can decrypt the keypair**. The stored hash is functionally a bearer token, not a verifier.

**Impact:** On a rooted device or with filesystem access, extracting the Argon2 hash from `oo_users` table gives full account access without knowing the password.

**Fix:** Use the platform's secure storage (Keychain/Keystore) for session persistence, or store a device-specific wrapping key rather than password-derived material.

---

## 🟠 S4. Pairing KDF skips Argon2 — fast brute-force

**File:** `user/crypto.rs:409-423`

```rust
fn pairing_key_material(password: &str, pin: &str) -> Vec<u8> {
    let mut material = Vec::with_capacity(password.len() + pin.len() + 1);
    material.extend_from_slice(password.as_bytes());
    material.push(0);
    material.extend_from_slice(pin.as_bytes());
    material
}
// ...
let pin_secret = crypto.derive_shared_secret(&material, pepper)?;
```

The pairing payload is encrypted using `derive_shared_secret(password||0||pin, pepper)` — a **fast** operation (single HMAC-level). The normal password path uses `hash_password_with_pepper` (Argon2), but pairing does not.

With a captured pairing payload, an attacker can:
- Try all 900,000 PINs × each candidate password at HMAC speed
- The 5-minute TTL is checked client-side after decryption — irrelevant to offline attack

**Fix:** Use `hash_password_with_pepper(password)` as input to the pairing KDF, adding proper Argon2 cost. Also add domain separation: `b"oo:pair:v3" || argon2_hash || pin`.

---

## 🟠 S5. `update_onboarding` has no concurrency protection

**File:** `user/onboarding.rs:22-60`

`update_onboarding` does `require_user` → mutate → `store_user` without `mutate_user()` locking. A concurrent `change_password` (which also does unlocked load → modify → save) could interleave and cause:
- Password change reverted (old encrypted keypair overwritten by onboarding's stale snapshot)
- Onboarding fields lost (password change overwrites with its snapshot)

**Impact:** Data corruption under concurrent mutations. The `encrypted_keypair` is especially dangerous to lose — user gets locked out.

**Fix:** Rewrite `update_onboarding` to use `mutate_user` or at least `lock_store`. The function is complex (conditional DHT identity creation + re-login), but the mutation portion should be under the lock. Similarly, `change_password` should use `mutate_user`.

---

## 🟠 S6. All AEAD operations use `None` for Associated Data (AAD)

**Files:** Every `encrypt_aead` / `decrypt_aead` call across the codebase.

```rust
crypto.encrypt_aead(&plaintext, &nonce, &secret, None)?;
```

Without AAD, ciphertexts are not bound to their intended context. An attacker with write access to the DHT or local storage could:
- Swap ciphertext between DHT subkeys (e.g., move keypair blob to profile subkey)
- Replay old ciphertexts after a password change
- Swap pairing payloads between users

**Fix:** Pass context as AAD: `Some(b"keypair:v2:<account_id>")`, `Some(b"pair:v3")`, `Some(b"subkey:0:<dht_key>")`, etc.

---

## 🟡 S7. Password KDF uses app pepper as salt (deterministic)

**File:** `helpers/crypto/encryption.rs::hash_password_with_pepper`

```rust
let hash = cs.hash_password(&password, &pepper)?;
```

The "salt" for Argon2 is the compile-time `OO_APP_PEPPER` — identical across all users and devices. This means:
- Same password → same hash on every device (enables rainbow tables within the app's user base)
- The pepper is embedded in the binary — not a real secret after distribution

**Fix:** Generate a per-user random salt at signup, store it alongside the user record. Use the pepper as an additional input, not the sole salt.

---

## 🟡 S8. PIN brute-force counter is UI-only, not enforced at the crypto layer

**Files:** `components/auth/pin_gate.rs:70-137`, `user/store.rs`

PIN attempts are tracked in the PIN gate component:
- Load count on mount
- Increment on failure
- Wipe data at 10 failures
- Clear on success

However:
- `verify_pin` and `verify_pin_hash` in `user/password.rs` have **no rate limiting** — they're pure functions
- Any code calling `verify_pin_hash` directly bypasses the counter
- A filesystem attacker can reset the counter in TableDB

**Fix:** Move attempt tracking into `verify_pin` itself (load → check lockout → verify → increment/clear). Accept that it's still bypassable with filesystem access, but at least centralize the logic.

---

## 🟡 S9. Pairing plaintext not zeroized after encryption

**File:** `user/crypto.rs:436`

```rust
let plaintext = encode_plaintext(dht_key, keypair, expires_at);
// ... encrypt ...
// plaintext is never zeroized — contains secret key bytes
```

The `encode_plaintext` builds a `Vec<u8>` containing the full keypair (public + secret key). After AEAD encryption, this buffer is dropped without zeroization. On the decryption side, `plaintext.fill(0)` is called (line 482), but the encryption side doesn't.

**Fix:** Add `plaintext.fill(0)` or use `Zeroizing<Vec<u8>>` after encryption.

---

## 🟡 S10. Temporary password/PIN buffers not zeroized

**Files:** `helpers/crypto/encryption.rs`, `user/password.rs`

Several flows copy sensitive data to `Vec<u8>` without zeroization:

| Function | Buffer | Zeroized? |
|----------|--------|-----------|
| `hash_password_with_pepper` | `password.as_bytes().to_vec()` | ❌ |
| `hash_password_with_pepper` | `pepper.to_vec()` | ❌ |
| `hash_pin` | `pin.as_bytes().to_vec()` | ❌ |
| `verify_pin_hash` | `pin.as_bytes().to_vec()` | ❌ |
| `derive_dht_secret_from_password` | `password.as_bytes().to_vec()` | ❌ |
| `pairing_key_material` | return value in caller | ✅ (`.fill(0)`) |
| `encrypt_keypair` | `keypair.to_string().into_bytes()` | ✅ (`.zeroize()`) |

**Fix:** Wrap password/PIN copies in `Zeroizing<Vec<u8>>` before passing to blocking tasks.

---

## 🟡 S11. DOB validation not enforced at the model layer

**Files:** `user/onboarding.rs:87-93`, `user/validation.rs:91`

`validate_dob` exists and is called in the UI (`post_register.rs:58`), but `update_onboarding` and `update_dob` accept raw `i32` values without validation:

```rust
pub async fn update_dob(username: &str, dob_yyyymmdd: i32) -> Result<()> {
    mutate_user(username, |user| {
        user.profile.dob = dob_yyyymmdd; // No validation!
        Ok(())
    }).await?;
```

**Fix:** Add `validate_dob` check in `update_onboarding` and `update_dob`.

---

## 🟡 S12. `do_login` sets session crypto before fallible operations

**File:** `user/auth.rs:244-252`

```rust
set_session_crypto(username, keypair.clone(), shared_secret); // Line 244 — side effect
if let Some(remember_me) = remember_me {
    if remember_me {
        store::store_password_hash(username, password_hash).await?; // Can fail
    }
    // ...
}
```

If `store_password_hash` fails, the caller gets an error, but `SESSION_CRYPTO` already contains decrypted secrets. The error propagates as a login failure, yet the session is partially established.

**Fix:** Move `set_session_crypto` to the end of `do_login`, after all fallible operations.

---

## 🔵 S13. Password validation allows NUL byte

**File:** `user/validation.rs:35-50`

```rust
_ => 8, // Everything else (including non-alphanumeric Unicode) is special
```

The `validate_password` function accepts `\0` as a "special character". This creates ambiguity with `pairing_key_material` which uses `\0` as a separator between password and PIN (`password + \0 + pin`).

**Fix:** Reject control characters (bytes `0x00–0x1F`) in password validation.

---

## 🔵 S14. Username existence disclosed via `AuthOutcome`

**File:** `user/auth.rs:20-28`

```rust
pub enum AuthOutcome {
    Authenticated(Box<User>),
    Incorrect,
    NotFound,
}
```

`NotFound` vs `Incorrect` reveals whether a username exists locally. In a local-only app this is low severity, but it's still an information leak.

**Fix:** Consider collapsing `NotFound` and `Incorrect` into a single `Failed` variant, or document the intentional choice.

---

## 🔵 S15. Pairing payload has no max-size check

**File:** `user/crypto.rs:469`

```rust
let data = URL_SAFE_NO_PAD
    .decode(base64_payload)
    .context("invalid base64url payload")?;
```

A malicious deep link or QR code could contain an arbitrarily large base64 string, causing unbounded allocation before the nonce-length check.

**Fix:** Check `base64_payload.len() < MAX_PAYLOAD_SIZE` before decoding (e.g., 1 KB is generous for a 109-byte plaintext + nonce + AEAD tag).

---

---

## 🟠 S16. `logout` destroys crypto while queue ops are still pending

**Files:** `user/auth.rs:93-101`, `sync/queue.rs`, `user/sync_bridge.rs`

The queue is designed to drain **all users' ops** concurrently — each op resolves
its own `IdentityContext::for_user(&op.username)` independently. The crypto
resolution has a two-tier fallback:

1. `get_session_dht_secret(username)` — in-memory `SESSION_CRYPTO` HashMap
2. `load_password_hash_opt(username)` → `derive_dht_secret` — stored hash in TableDB

**`logout` destroys both tiers:**
```rust
clear_session_crypto(username);       // kills tier 1
delete_password_hash(username);       // kills tier 2
```

Any of the user's pending ops that haven't drained yet will fail on every
subsequent attempt (`IdentityContext` can't resolve a secret), retry with
backoff, and eventually DLQ. **Those ops are silently lost.**

This is especially dangerous for `CreateIdentity` ops enqueued during
onboarding — user completes setup, logs out before the network syncs,
and their DHT identity is never created.

Note: user-switch **without** logout (e.g., app restart auto-login for a
different user) is safe — the old user's session crypto stays in the
HashMap and their stored hash stays in TableDB, so their ops keep draining.

**Fix options (pick one):**
- **Drain-before-clear:** During logout, wait for the user's pending ops to
  finish (with a timeout) before clearing their crypto.
- **Keep tier-2 alive:** Don't delete the stored password hash on logout;
  only delete it on explicit account deletion. Ops can still resolve via
  the slow path. The hash is already password-derived (not plaintext), so
  leaving it is comparable to the existing `remember_me` risk.
- **Mark as deferred:** On logout, flag the user's pending ops as
  "owner-offline" so the queue skips them instead of failing them.

---

## 🟡 S19. `change_password` doesn't use `mutate_user` — no locking

**File:** `user/password.rs:37-100`

Similar to S5 (`update_onboarding`), `change_password` does:
```rust
let mut user = require_user(username).await?;
// ... decrypt old, encrypt new ...
user.encrypted_keypair = encrypt_keypair(&keypair, &new_secret).await?;
store_user(&user).await?;
```

Without `mutate_user` / `lock_store`. A concurrent `update_security` or `update_onboarding` (which DO use locking now) could interleave, and whichever writes last wins — potentially reverting the re-encrypted keypair.

**Fix:** Use `mutate_user` for the local mutation portion of `change_password`.

---

## Summary — Priority Action List

| # | Severity | Issue | Status |
|---|----------|-------|--------|
| S1 | 🔴 | `verify_password` sets session crypto | ✅ `verify_credentials_only` — pure check, no side effects |
| S2 | 🔴 | Session crypto before second-factor | ✅ `dht_secret` on `UserRuntime`, installed in `finalize_admission` |
| S3 | 🔴 | `remember_me` stores bearer credential | ✅ Device-key AEAD wrapping in `oo_device` table |
| S4 | 🟠 | Pairing KDF skips Argon2 | ✅ v4 payload: `hash_password_with_pepper` + domain-separated key material |
| S5 | 🟠 | `update_onboarding` no lock | ✅ `lock_store` guard around mutation |
| S6 | 🟠 | AEAD without AAD | ✅ `Some(b"oo:keypair:v1")` AAD + legacy fallback migration |
| S16 | 🟠 | Logout destroys crypto while ops pending | ✅ Password hash preserved on logout, only deleted on account deletion |
| S7 | 🟡 | Deterministic Argon2 salt | ✅ Per-user random salt in Cap'n Proto field, legacy pepper fallback |
| S8 | 🟡 | PIN counter UI-only | ✅ Attempt tracking in `verify_pin` (bail at ≥10) |
| S9 | 🟡 | Pairing plaintext not zeroized | ✅ `plaintext.fill(0)` after encryption |
| S10 | 🟡 | Temp password buffers not zeroized | ⚠️ Deferred — requires `Zeroizing` wrappers in spawn_blocking closures |
| S11 | 🟡 | DOB not validated at model layer | ✅ `validate_dob` in `update_onboarding` + `update_dob` |
| S12 | 🟡 | Session crypto before fallible ops | ✅ `store_password_hash` error → `report_nonfatal` |
| S19 | 🟡 | `change_password` no locking | ✅ `lock_store` guard around load→mutate→save |
| S13 | 🔵 | Password allows NUL | ✅ Rejects bytes < 0x20 |
| S14 | 🔵 | Username enumeration | ⚠️ Deferred — low severity, intentional UX choice |
| S15 | 🔵 | Pairing payload no max size | ✅ Rejects payloads > 1024 chars |
