---
description: DHT child record architecture with chat support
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
- `SyncPointers { totp, contacts, conversations }` — Default + Reconcile + Hydrate ✓
- Extensible: add more child pointers as features are added

### Auto-Migration (veilid/dht_sync.rs)
`ensure_child_record(pointer, expected_count, secret, keypair) → (RecordKey, ChildPointer, bool)` ✓
- None → create DFLT(expected), return true
- Some with matching count → return false
- Some with smaller count → create new, copy subkeys 0..old, return true
- Runs during: startup access, pairing, watcher pulls

### Constants
- `SUBKEY_POINTERS: u32 = 4` (dht_sync.rs)
- `CHILD_SUBKEY: u32 = 0` + `TOTP_EXPECTED_SUBKEYS: u16 = 1` (totp.rs)
- `CONTACTS_EXPECTED_SUBKEYS: u16 = 1` (chat/contact.rs)
- `CONVERSATION_SUBKEY_COUNT: u16 = 4` (chat/conversation.rs)
- `SUBKEY_CONVERSATION_META: u32 = 0`, `SUBKEY_LOCAL_MESSAGES: u32 = 1`, `SUBKEY_REMOTE_POINTER: u32 = 2`, `SUBKEY_GROUP_MEMBERSHIP: u32 = 3`

### Chat Child Records
- **Contacts**: DFLT(1) child record, subkey 0 = `ContactList` (automerge CRDT)
- **Conversations**: DFLT(4) child record per conversation
  - Subkey 0: `ConversationMeta` (automerge CRDT) — includes typing_at, read_up_to
  - Subkey 1: `ChatMessageList` (automerge CRDT) — local user's messages
  - Subkey 2: `RemotePointer` — other user's conversation record key
  - Subkey 3: `GroupMembership` (automerge CRDT)

### Conversation Creation Flow
1. `add_contact_from_input()` creates conversation DFLT(4) record via `create_conversation_record()`
2. Writes `RemotePointer` in subkey 2 with the contact's DHT key
3. Adds `ConversationEntry` to user's `ConversationIndex` child record
4. Syncs both contact list and conversation index to DHT

### Typing Indicators
- `ConversationMeta.typing_at` — timestamp when other user started typing (0 = not typing)
- `is_typing()` — returns true if within last 5 seconds
- `set_typing_indicator()` / `clear_typing_indicator()` — DHT helpers
- UI polls every 2 seconds via `use_future` to check typing state
- Shows animated dots (`loading loading-dots`) when remote is typing

### Read Receipts
- `ConversationMeta.read_up_to` — timestamp of last read message
- `ChatMessage.read_at` — timestamp when recipient read this message
- `mark_messages_read()` — DHT helper to update read_up_to
- UI shows "Read" / "Delivered" / "Sending..." in chat footer

### Implementation Status
All features operational: contacts, conversations, group chat, typing indicators, read receipts, dictionary learning, versioned dictionaries, cross-device dict sync.

### Dictionary Training Fixes (2026-03-21)
- Fixed compression domain mismatch in `dict_sync.rs`: chat dictionary now correctly uses `CompressionDomain::Chat`
- Fixed `validate_improvement()` in `dict_trainer.rs`: now uses actual compression tests instead of heuristics
- Fixed `load_base_samples()`: preserves full `sender:content` format for better training
- Added `src/bin/sample_generator.rs`: generates real binary samples for training
- Updated `build.rs`: loads both text and binary samples, expands chat samples with variations

### Dictionary Training Optimizations (2026-03-21)
- Removed dead code: `compress_chat()`, `compress_structured()`, `decompress_chat()`, `decompress_structured()`, `swap_chat_dict()`, `swap_structured_dict()`, `spawn_sync_checker()`
- Optimized `validate_improvement()`: reuses Compressor instances (4 instead of 30)
- Pre-allocated in `compress()`: single allocation instead of two
- Pre-allocated in `expand_chat_samples()`: capacity for 3x expansion upfront
- Simplified `discover_dict_versions()`: single filter_map with strip_prefix
- Hoisted `#[cfg(unix)]` use to file header in dict_trainer.rs

### Clippy Cleanup (2026-03-21)
- Fixed all `expect_used`/`panic` violations: init returns `Result`, callers use `unwrap_or_else`
- Removed ~25 unreachable emoji patterns, made `is_emoji_char`/`is_emoji_modifier` const fn
- Scoped RwLock guards, removed async from 6 functions
- Clippy errors: 51→3 (wildcard matches in chat models only)

### Dictionary Sync Wiring (2026-03-21)
- `dict_trainer::publish_dict_to_dht()` — publishes version+blobs after training
- `dht_watcher` — calls `dict_sync::check_and_sync()` after identity sync
- `dht_store/table_store` — calls `recompression_manager::track_version()` on read
- `table_store::open_raw()` — exposes raw TableDB for recompression
- `recompression_manager` — real table iteration via `get_keys()` + `load()`/`store()`
- `training_queue` — consolidated `load_aggregated_*` into `load_aggregated(col, key)`
