# Message Persistence & Pagination Architecture

## Problem

Messages are stored in a single DHT subkey per member (head page). Veilid DHT has a hard **32KB per subkey value** limit. After zstd compression + AEAD encryption + automerge framing, a head page can hold approximately **150–300 messages** before the DHT write silently fails.

**Current failure modes:**
1. **Silent DHT overflow** — `reconcile_write_open` fails when compressed payload exceeds 32KB. Messages exist locally but never sync. No error surfaced to user.
2. **New-device message loss** — `hydrate_conversation` pulls head page from DHT. Messages that couldn't fit in the head page are unrecoverable from DHT. The old device must be online for pairing to get full history.
3. **No pagination** — `LocalConversation.messages` is a flat `Vec<FeedMessage>` with no archival. Memory grows unbounded as conversations age.
4. **All-members page corruption** — Fixed in this session (Task 13: `my_message_page`), but the single-page model remains the root cause.

## Constraints

| Constraint | Value |
|---|---|
| DHT subkey max value | 32,768 bytes (32KB) |
| SMPL record max subkeys | 1,024 |
| SMPL subkeys per member | 2 (feed meta + head page) — fixed at creation |
| DFLT record max subkeys | 16 (default), up to 1,024 |
| Compression | zstd level 22 with trained dictionary |
| Encryption | AEAD per-subkey |
| Merge strategy | Automerge CRDT |
| Local storage | Cap'n Proto snapshots (col 0) + automerge (col 1) |

## Design

### Core Idea: Linked Page Chain via DFLT Child Records

Each member's message history is a **backward-linked chain of pages**. The SMPL subkey holds only the **head page** (most recent messages). Older pages spill into a per-member DFLT child record.

```
SMPL record (conversation)
├── subkey 0: manifest
├── subkey 1: roster
├── subkey 2: key ring
├── subkey 3: member[0] feed meta  ← has archive_key field
├── subkey 4: member[0] head page  ← recent msgs + prev_page_key
├── subkey 5: member[1] feed meta
├── subkey 6: member[1] head page
└── ...

DFLT record (member[0] archive)  ← pointed to by feed meta
├── subkey 0: page index (page count, seq ranges)
├── subkey 1: page 1 (oldest)
├── subkey 2: page 2
├── ...
├── subkey 15: page 15
└── (if full, subkey 0 contains pointer to next DFLT)
```

### Page Lifecycle

```
send_message():
  1. Append to local messages Vec
  2. Build my_message_page() — filter to sender's messages only
  3. Check: compressed_size(head_page) > PAGE_THRESHOLD?
     YES → rotate_page():
       a. Freeze current head as archive page
       b. Ensure archive DFLT record exists (create if first overflow)
       c. Write frozen page to next archive subkey
       d. Update page index in archive subkey 0
       e. Update feed_meta.archive_key (if newly created)
       f. Start fresh head page with only the NEW message
       g. Enqueue ConvFeedSync (head) + ConvArchiveSync (archive page)
     NO → normal path:
       a. Enqueue ConvFeedSync (head page only)
```

### Size Budget

| Component | Budget |
|---|---|
| Raw subkey limit | 32,768 bytes |
| AEAD overhead (nonce + tag) | ~44 bytes |
| Compression header | ~16 bytes |
| Automerge framing | ~200–500 bytes |
| **Usable payload** | **~28,000 bytes** |
| Avg message (compressed) | ~80–150 bytes |
| **Messages per page** | **~180–350** |
| **PAGE_THRESHOLD** | **24,000 bytes** (pre-compression estimate, ~75% of limit) |

With DFLT(16): 15 data subkeys × ~250 msgs = **~3,750 messages per archive record**.
Chain 4 archives = **~15,000 messages** before needing a 5th link.

### New-Device Hydration (Full History Recovery)

```
hydrate_conversation():
  1. Load key ring → unwrap conversation key (existing)
  2. Load manifest + roster (existing)
  3. For each member in roster:
     a. Load feed meta → get archive_key
     b. Load head page from SMPL subkey (recent messages)
     c. If archive_key exists:
        i.  Open archive DFLT record
        ii. Load page index (subkey 0) → get page count
        iii.Load all archive pages (subkeys 1..N)
        iv. If page index has next_archive_key, follow chain
     d. Merge all pages (archive oldest → head newest) in timestamp order
  4. Save merged messages to LocalConversation
```

### Data Model Changes

**`ParticipantFeedMeta`** — add fields:
```rust
pub struct ParticipantFeedMeta {
    pub last_seq: u64,
    pub last_message_at: u64,
    pub archive_key: String,      // NEW: DFLT record key for archived pages
    pub archive_page_count: u32,  // NEW: total pages in archive chain
    pub head_page_start_seq: u64, // NEW: first seq in current head page
}
```

**`MessagePage`** — `prev_page_key` already exists, just needs wiring.

**New: `ArchiveIndex`** — stored in archive DFLT subkey 0:
```rust
pub struct ArchiveIndex {
    pub page_count: u32,
    pub next_archive_key: String,  // chain to older DFLT when this one fills
    pub seq_ranges: Vec<(u64, u64)>,  // (start_seq, end_seq) per page subkey
}
```

**`LocalConversation`** — no structural change. Keeps flat `messages: Vec<FeedMessage>`. Pagination is a DHT concern; locally we merge all pages into one timeline.

### New Op Types

| OpType | Payload | Handler |
|---|---|---|
| `ConvArchiveSync` | target_key (manifest) | Write archive page to DFLT subkey |
| `ConvFeedMetaSync` | target_key (manifest) | Write updated feed meta (archive_key) |

### Backward Compatibility

- **Existing conversations** — no archive_key in feed meta. Head page contains all messages (up to overflow). No migration needed.
- **First overflow** — triggers archive DFLT creation. Archive key written to feed meta. Old peers see the new feed meta field (automerge ignores unknown fields gracefully).
- **Old client reads new conversation** — loads head page normally. Doesn't know about archive → sees only recent messages. Acceptable degradation.
- **New client reads old conversation** — no archive_key in feed meta → head page is the full history. Works as today.

### Local Storage Changes

**Compaction** — `LocalConversation` gets automerge dual-format support:
1. Add automerge column to `oo_conversations` writes
2. When automerge doc exceeds compaction threshold → archive snapshot
3. Retention policy applies to conversation snapshots

**Memory** — for conversations with 10K+ messages, consider lazy loading: only keep recent N messages in memory, load archive pages on scroll. This is a UI optimization, not a persistence concern.

### Error Handling

- **Archive DFLT creation fails** — keep messages in head page (may exceed 32KB). Log error. Retry via pending op queue.
- **Archive page write fails** — retry via `ConvArchiveSync` pending op. Head page still has the "overflow" messages until archive succeeds.
- **Head page exceeds 32KB** — the DHT write will fail. Detect this BEFORE writing: estimate compressed size, trigger rotation proactively.
- **Size estimation** — pre-compress a sample or track running average bytes-per-message to estimate when rotation is needed.

### Implementation Phases

**Phase 1: Size-aware head page (prevent silent overflow)**
- Add pre-write size check in `sync_conv_feed`
- If compressed payload would exceed 32KB, truncate to recent N messages for DHT write
- Log warning when approaching limit
- No archive yet — just prevents data corruption

**Phase 2: Archive DFLT creation + page rotation**
- Create archive DFLT record on first overflow
- Write frozen pages to archive subkeys
- Update feed meta with archive_key
- New `ConvArchiveSync` op type + handler

**Phase 3: Hydration with archive chain**
- Update `hydrate_conversation` to follow archive chain
- Update watcher to load archive pages for full history
- Test with multi-page conversations

**Phase 4: Local compaction + retention**
- Add automerge dual-format to `oo_conversations`
- Compaction for conversation automerge docs
- Retention policy applies to conversation snapshots

**Phase 5: Lazy loading (UI optimization)**
- Only load recent messages in memory
- Load archive pages on demand (scroll up)
- Virtual scrolling for long conversations

## Open Questions

1. **Archive record encryption** — use conversation key (same as SMPL subkeys) or member-specific key?
   → Conversation key — all members can read all archive pages.

2. **Who creates the archive record?** — the member who overflows.
   → Each member creates their own archive DFLT. Only the member can write to it.

3. **Archive record ownership** — DFLT records have a single owner keypair.
   → Member uses their own keypair. Archive is write-owned by the member, readable by anyone with the conversation key.

4. **Deletion** — how to handle message deletion across archive pages?
   → Tombstone in head page. Archive pages are immutable (append-only history).

5. **Group conversations** — N members × archive chains.
   → Each member independently manages their own archive. Hydration iterates all members.
