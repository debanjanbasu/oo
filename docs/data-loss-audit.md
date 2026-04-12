# Data Loss Audit — All Paths Where Data Can Be Lost

Systematic audit of every data write/read path in the codebase where data can be permanently lost due to DHT unreliability, network issues, device loss, or code bugs.

## Severity Legend

- 🔴 **Critical** — data loss is likely under normal usage
- 🟠 **High** — data loss under adverse conditions (offline, DHT flaky)
- 🟡 **Medium** — data loss possible but rare edge case
- 🟢 **Low** — theoretical risk, unlikely in practice

---

## 🔴 D1: Message overflow — head page exceeds 32KB DHT limit

**Path:** `sync_conv_feed` → `reconcile_write_open` → DHT write fails silently when compressed payload > 32KB

**Impact:** After ~150–300 messages per member, DHT sync stops. Messages exist locally but:
- New device pairing → only gets whatever fits in 32KB
- Device loss → all overflow messages gone forever
- No error surfaced to user

**Fix:** Message pagination (see `docs/message-persistence-plan.md`)

---

## 🔴 D2: Conversation creation is DHT-first, not local-first

**Path:** `create_smpl_conversation` (record.rs:96–200)

**Sequence:**
1. Create SMPL DHT record ← **DHT call, can fail**
2. Generate conversation key ← **in-memory only**
3. Write manifest/roster/key_ring to DHT ← **DHT call, can fail**
4. Save locally ← **only happens if ALL DHT calls succeed**

**Impact:** If DHT fails at step 1-3, the conversation key is lost forever. No retry possible because the key was never persisted. The contact stays "Pending" but retry (`retry_pending_contact`) generates a NEW conversation — the old one is orphaned.

**Fix:** Generate conversation key → save locally (with manifest/roster/key_ring) → THEN create DHT record via pending op queue. If DHT fails, retry uses the same saved conv key.

---

## 🔴 D3: Key ring only on DHT — no local backup of wrapped keys

**Path:** `create_smpl_conversation` writes key_ring to DHT subkey 2 (unencrypted). Local `LocalConversation.key_ring` is saved AFTER DHT succeeds. But if a NEW member is added later and the key_ring update fails on DHT, the new member's wrapped key is lost.

**Also:** `sync_conv_key_ring` (record.rs:311–331) writes key_ring to DHT. If DHT write fails, the enqueued pending op will retry, but the data came from the local copy — so this path IS safe as long as the local save in `invite.rs` succeeded first.

**Impact:** New member can't decrypt conversation if their wrapped key never made it to DHT AND the inviter's device is lost.

**Fix:** Always save key_ring locally BEFORE writing to DHT. Key_ring is unencrypted on DHT but the wrapped keys are useless without the member's private key.

---

## 🟠 D4: Identity creation is DHT-first

**Path:** `create_identity` (sync_ops.rs:62) → `create_identity_record` (record.rs:53)

**Sequence:**
1. Create DHT DFLT record ← **DHT call**
2. Write profile/security/app_state/keypair to DHT subkeys ← **DHT calls**
3. Set dht_key on local User ← **only after DHT succeeds**

**Mitigated by:** This runs via pending op queue (`CreateIdentity` op type), so failures retry. But if the DHT record is created (step 1) but subkey writes fail (step 2), the identity record exists on DHT with partial data.

**Impact:** Partial identity on DHT → other devices see incomplete profile. Retry will re-create (idempotent check exists).

**Residual risk:** Low — pending op retry handles this.

---

## 🟠 D5: Pairing hydration assumes DHT is fully available

**Path:** `accept_pairing` (pairing.rs) → `hydrate_all_conversations` → `hydrate_conversation`

**Sequence:**
1. New device scans QR/enters PIN
2. Decrypts keypair from DHT
3. Loads ALL conversations from DHT (key_ring → manifest → roster → pages)
4. Saves locally

**Impact:** If DHT is flaky during pairing:
- Some conversations may fail to hydrate (non-fatal, logged)
- Partially hydrated state saved locally
- No automatic re-hydration later — the pairing flow is a one-shot
- Messages from conversations that failed to hydrate are lost unless user re-pairs

**Fix:** Track which conversations failed to hydrate. On next app launch, retry failed hydrations. Store a "hydration incomplete" flag per conversation.

---

## 🟠 D6: DHT write failures in sync queue are retried but eventually dead-lettered

**Path:** `sync/queue.rs` drain loop → handler fails → retry with backoff → after max attempts → move to dead letter queue

**Impact:** Dead-lettered ops are never automatically retried. User can manually retry from Activity modal, but most users won't know to do this. The local data is safe, but it will never reach DHT → other devices never see the update.

**What's dead-lettered:** Profile changes, security changes, conversation feed updates, key_ring changes, app_state changes.

**Fix:** Periodic dead-letter retry (e.g., on network reconnect). Or auto-retry dead letters when network comes back.

---

## 🟡 D7: TOTP tokens — delete on one device, DHT sync fails

**Path:** User deletes TOTP token → saved locally → enqueued for DHT sync → DHT fails → dead-lettered

**Impact:** Token deleted locally but still exists on DHT. Other device still shows the token. When DHT eventually syncs, automerge CRDT merge may RESURRECT the deleted token (CRDTs are add-biased by default).

**Fix:** Automerge handles deletions via tombstones if using `Reconcile` correctly. Verify TOTP deletion uses proper CRDT semantics (remove from list, not just filter).

---

## 🟡 D8: Contact list divergence across devices

**Path:** Same as D7 — contact operations (add/remove/update status) go through CrdtModel pipeline. DHT sync failures → stale contact list on other devices.

**Impact:** Contacts appear/disappear inconsistently across devices until sync catches up.

**Residual risk:** Low — sync queue retries. Dead-lettered contact ops auto-resolve on next successful sync.

---

## 🟡 D9: Dictionary sync failure — compression mismatch

**Path:** `dict_sync::check_and_sync` → writes trained dictionary to DHT subkeys 5-6

**Impact:** If dictionary sync fails, devices may have different compression dictionaries. Messages compressed with dict version N can't be decompressed by a device with dict version N-1.

**Mitigated by:** Compression codec has version headers. Decode failures fall back gracefully.

**Residual risk:** Low — dictionaries converge eventually via watcher.

---

## 🟡 D10: Password change — re-encryption window

**Path:** `change_password` (password.rs) → re-encrypts keypair with new password → writes new hash to DHT

**Sequence:**
1. Decrypt keypair with old password
2. Re-encrypt with new password
3. Save locally
4. Enqueue keypair DHT sync
5. Enqueue subkey re-encryption

**Impact:** If app crashes between step 3 and step 5, some DHT subkeys are encrypted with the old secret, keypair is encrypted with the new password. Other device using old password can still decrypt DHT subkeys. But the local device now needs the new password for the keypair.

**Mitigated by:** Store lock prevents concurrent mutations. Pending ops will retry steps 4-5.

**Residual risk:** Low — would need crash at exact moment.

---

## 🟢 D11: Route blob stale on DHT

**Path:** `publish_local_route` writes route blob to DHT subkey 8. Route has 10-minute TTL check.

**Impact:** If publish fails, peers can't send signals to this device. Signals are ephemeral (typing, read receipts, new-data nudges). Messages themselves sync via DHT watches, not signals.

**Not a data loss risk** — signals are convenience, not durability.

---

## Summary: Priority Fixes

| ID | Severity | Description | Fix Complexity |
|---|---|---|---|
| D1 | 🔴 | Message overflow (32KB limit) | High — pagination architecture |
| D2 | 🔴 | Conversation creation DHT-first | Medium — reorder to local-first |
| D3 | 🔴 | Key ring not saved before DHT | Low — save locally first |
| D4 | 🟠 | Identity creation partial DHT | Low — already retried via queue |
| D5 | 🟠 | Pairing hydration one-shot | Medium — track + retry failed |
| D6 | 🟠 | Dead-lettered ops never auto-retry | Medium — network-change trigger |
| D7 | 🟡 | CRDT resurrection on sync delay | Low — verify tombstone semantics |
| D8 | 🟡 | Contact list divergence | Low — existing retries sufficient |
| D9 | 🟡 | Dictionary sync mismatch | Low — version headers handle it |
| D10 | 🟡 | Password change re-encryption | Low — store lock + retry |
| D11 | 🟢 | Route blob stale | None — ephemeral by design |
