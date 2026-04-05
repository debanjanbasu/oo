# Automerge Architecture — Dual-Format Storage

## Design Principle

**Cap'n Proto for speed, Automerge for correctness.**

Every persisted model falls into one of these categories:

| Category | Read format | Merge format | Examples |
|----------|-----------|-------------|----------|
| `CrdtModel` | Cap'n Proto (col 0) | Automerge `doc.merge()` (col 1) | ContactList, TotpTokenList, ConversationIndex |
| `DhtSubkey` | Automerge (DHT only) | Automerge reconcile | SyncProfile, SyncSecurity, SyncAppState, SyncPointers |
| `ConvSubkey` | Cap'n Proto (via LocalConversation col 0) | Automerge reconcile | ConversationManifest, ConversationRoster, ConversationKeyRing |
| `Packable` | Cap'n Proto | N/A (non-CRDT) | User |
| Local-only | Cap'n Proto (col 0) + Automerge (col 1) | Automerge reconcile | AppState, LocalConversation |
| Ephemeral | N/A | N/A | ConversationMetaSnapshot, ChatPattern |

## CrdtModel Trait (child DHT records)

```rust
pub trait CrdtModel: Default + Reconcile + Hydrate + 'static {
    const ID: &'static str;
    const DISPLAY_NAME: &'static str;
    const SUBKEY: u32 = 0;
    const CHILD_SUBKEYS: u16 = 1;
    const OP_TYPE: OpType;
    fn feature_id() -> FeatureId;
    fn pack(&self) -> Result<Vec<u8>>;      // Cap'n Proto
    fn unpack(bytes: &[u8]) -> Result<Self>; // Cap'n Proto
}
```

## ConvSubkey Trait (conversation SMPL record subkeys)

```rust
pub trait ConvSubkey: Reconcile + Hydrate + Default {
    const SUBKEY: u32;           // Static subkey in SMPL record
    const ENCRYPTED: bool = true; // AEAD vs plain-compressed
}
```

| Type | SUBKEY | ENCRYPTED |
|------|--------|-----------|
| ConversationManifest | 0 | true |
| ConversationRoster | 1 | true |
| ConversationKeyRing | 2 | false |
| ParticipantFeedMeta | dynamic | true |
| MessagePage | dynamic | true |

## Storage Layout

### CrdtModel tables (e.g. `oo_contacts`)
| Column | Format | Purpose |
|--------|--------|---------|
| 0 | Cap'n Proto | Fast zero-copy reads |
| 1 | Automerge doc | CRDT merge via `doc.merge()` |

### `oo_conversations` table
| Column | Format | Purpose |
|--------|--------|---------|
| 0 | Cap'n Proto (LocalConversation envelope with embedded automerge sub-blobs) | Fast reads |
| 1 | Automerge doc (full LocalConversation) | CRDT history |

### `oo_app_state` table
| Column | Format | Purpose |
|--------|--------|---------|
| 0 | Cap'n Proto (AppState) | Fast reads |
| 1 | Automerge doc (SyncAppState projection) | CRDT history |

## Data Flow

```
Read:   TableDB col 0 → Cap'n Proto unpack → Rust struct (fast)
Write:  Rust struct → Cap'n Proto pack (col 0) + reconcile into automerge doc (col 1)
        → auto-compact if doc > 16KB (archive snapshot, fresh doc)
Merge:  DHT remote doc + local automerge doc (col 1) → doc.merge() → save both cols
DHT:    load local struct → reconcile_write (loads existing DHT doc, merges, stores)
```

## Compaction & Time-Travel

### Compaction
When `save_local` detects the automerge doc exceeds 16KB:
1. Archive current Cap'n Proto snapshot to `oo_snapshots` table with timestamp
2. Replace automerge doc with fresh one (no history) — merge still works via reconcile
3. Prune old snapshots per retention policy

### Retention Policy (synced via `SyncAppState.retention_policy`)
- `Days30` (default) — keep snapshots for 30 days
- `Days90` — keep snapshots for 90 days
- `Forever` — keep all snapshots (100 hard cap)

### Time-Travel API (`helpers::sync::snapshots`)
- `list_snapshots::<T>(key)` — browse archived snapshots
- `load_snapshot::<T>(key, timestamp)` — load a historical state
- `create_manual_snapshot::<T>(key, value)` — user-initiated backup
- `delete_all::<T>(key)` — clear all (account deletion)
- `maybe_compact::<T>(...)` — auto-compact (called by `save_local`)
