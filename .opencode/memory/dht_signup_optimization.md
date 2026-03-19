---
description: DHT child record architecture and migration plan
label: dht_signup_optimization
limit: 5000
read_only: false
---
## DHT Child Record Architecture

### Schema Change
- Identity record: DFLT(5) → DFLT(16), `IDENTITY_SUBKEY_COUNT = 16`
- Subkey 4: was TOTP → now Pointers (`SyncPointers` automerge CRDT)
- TOTP moves to own child record DFLT(1), key stored in `SyncPointers.totp`

### New Types (models/sync.rs)
- `ChildPointer { key: String, subkey_count: u16 }` — Reconcile + Hydrate
- `SyncPointers { totp: Option<ChildPointer> }` — Default + Reconcile + Hydrate
- Extensible: add `contacts: Option<ChildPointer>`, etc. later

### Auto-Migration (dht_sync.rs)
`ensure_child_record(pointer, expected_count, secret, keypair) → (RecordKey, ChildPointer, bool)`
- None → create DFLT(expected), return true
- Some with matching count → return false
- Some with smaller count → create new, copy subkeys 0..old, return true
- Runs during: startup access, pairing, watcher pulls

### Constants
- `SUBKEY_POINTERS: u32 = 4` (dht_sync.rs)
- `CHILD_SUBKEY: u32 = 0` + `TOTP_EXPECTED_SUBKEYS: u16 = 1` (totp.rs)

### Files to Change (12)
1. models/sync.rs — add ChildPointer + SyncPointers
2. veilid/dht_sync.rs — DFLT(16), SUBKEY_POINTERS, ensure_child_record, read/write_pointers, update create_identity_record + sync_from_dht return type
3. models/totp.rs — remove SUBKEY_TOTP, add CHILD_SUBKEY + TOTP_EXPECTED_SUBKEYS, retarget sync_to_dht/load_from_dht to child key
4. veilid/sync_queue.rs — sync_totp resolves child key via pointers; add OpType::Pointers + sync_pointers
5. veilid/dht_watcher.rs — sync_from_dht returns pointers; pull_totp uses child key
6. components/features/totp.rs — resolve child key from pointers before DHT ops
7. models/user/pairing.rs — read pointers, ensure_child_record, pull TOTP (fixes gap)
8. models/pending_operation.rs — add OpType::Pointers variant
9. schemas/pending_operation.capnp — add pointers @5
10. components/overlays/sync_status.rs — add Pointers display name
11. models/user/onboarding.rs — no code changes (handled by create_identity_record)
12. AGENTS.md — update all DFLT(5)→16, subkey 4, child record docs
