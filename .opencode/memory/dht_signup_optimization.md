---
description: DHT child record architecture — fully implemented
label: dht_signup_optimization
limit: 5000
read_only: false
---
## DHT Child Record Architecture ✓ IMPLEMENTED

### Schema Change
- Identity record: DFLT(5) → DFLT(16), `IDENTITY_SUBKEY_COUNT = 16` ✓
- Subkey 4: was TOTP → now Pointers (`SyncPointers` automerge CRDT) ✓
- TOTP moves to own child record DFLT(1), key stored in `SyncPointers.totp` ✓

### Types (models/sync.rs)
- `ChildPointer { key: String, subkey_count: u16 }` — Reconcile + Hydrate ✓
- `SyncPointers { totp: Option<ChildPointer> }` — Default + Reconcile + Hydrate ✓
- Extensible: add `contacts: Option<ChildPointer>`, etc. later

### Auto-Migration (veilid/dht_sync.rs)
`ensure_child_record(pointer, expected_count, secret, keypair) → (RecordKey, ChildPointer, bool)` ✓
- None → create DFLT(expected), return true
- Some with matching count → return false
- Some with smaller count → create new, copy subkeys 0..old, return true
- Runs during: startup access, pairing, watcher pulls

### Constants
- `SUBKEY_POINTERS: u32 = 4` (dht_sync.rs)
- `CHILD_SUBKEY: u32 = 0` + `TOTP_EXPECTED_SUBKEYS: u16 = 1` (totp.rs)

### Implementation Status
All 12 files have been updated. The child record architecture is complete and operational.

### Additional Improvements Made
- `From<&User>` impls for `SyncProfile` / `SyncSecurity` (eliminates manual field extraction)
- `From<OpType>` / `From<capnp::OpType>` impls (eliminates duplicate match arms)
- `load_ops_by_ids` helper in `pending_ops.rs` (deduplicates batch loading)
- Generic `enqueue_op<T: Reconcile>` in `user/sync.rs`
- Dead-letter migration wired into `mark_failed`
- Tight retry loop fixed in `sync_queue.rs`
- `ShareData` struct replaces 4-element tuple in pairing component
