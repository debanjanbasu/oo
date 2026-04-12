//! Pending operations queue for offline-first sync.
//!
//! Operations are persisted to `TableDB` when offline and processed when network
//! becomes available. Failed operations after max retries move to dead-letter queue.

use std::{
    collections::{BTreeSet, HashMap},
    future::Future,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

use anyhow::Result;
use tokio::sync::RwLock;
use veilid_core::TableDB;

use crate::{
    helpers::migration::enqueue_stale_rewrite,
    helpers::sync::sync_status::refresh_sync_status,
    models::pending_operation::{
        OpType, PENDING_OP_SCHEMA_VERSION, PendingOperation, seed_next_id,
    },
    sync::queue as sync_queue,
    veilid::table_store,
};

pub const PENDING_OPS_TABLE: &str = "oo_pending_ops";
pub const PENDING_OPS_COLS: u32 = 2;
pub const COL_PENDING: u32 = 0;
pub const COL_DEAD_LETTER: u32 = 1;

pub const MAX_RETRIES: u8 = 5;
pub const BACKOFF_BASE_MS: u64 = 1_000;
pub const MAX_BACKOFF_MS: u64 = 3_600_000;
const PENDING_OP_TYPE_NAME: &str = "PendingOperation";

// ---------------------------------------------------------------------------
// Key helpers
// ---------------------------------------------------------------------------

pub const fn id_to_key(id: u64) -> [u8; 8] {
    id.to_le_bytes()
}

pub fn key_to_id(key: &[u8]) -> Option<u64> {
    key.try_into().ok().map(u64::from_le_bytes)
}

// ---------------------------------------------------------------------------
// In-memory key indexes
// ---------------------------------------------------------------------------

/// Dedup key: `(username, op_type, target_key)`. The optional `target_key`
/// prevents conversation ops for different records from squashing each other.
type DedupKey = (Arc<str>, OpType, Option<Arc<str>>);

fn dedup_key_for(op: &PendingOperation) -> DedupKey {
    (
        op.username.clone(),
        op.op_type,
        op.target_key.as_deref().map(Arc::from),
    )
}

fn should_squash(op_type: OpType) -> bool {
    op_type != OpType::Chat
}

const fn pending_entry(op: &PendingOperation) -> (u64, u64, u64) {
    (op.scheduled_at, op.sequence_number, op.id)
}

struct Indexes {
    /// Pending operations sorted by (`scheduled_at`, `sequence_number`, id).
    /// Ready ops (`scheduled_at=0`) always sort before future-scheduled ones,
    /// preventing a failed op from blocking later ready ops.
    pending: BTreeSet<(u64, u64, u64)>,
    /// O(1) lookup from op id -> pending index entry.
    pending_by_id: HashMap<u64, (u64, u64, u64)>,
    dead_letter: BTreeSet<u64>,
    /// Maps `(username, OpType, target_key)` → id for dedup on enqueue.
    dedup: HashMap<DedupKey, u64>,
    /// Reverse index for O(1) dedup cleanup on remove/retry/dead-letter transitions.
    dedup_by_id: HashMap<u64, DedupKey>,
}

impl Indexes {
    fn remove_dedup(&mut self, id: u64) {
        if let Some(dk) = self.dedup_by_id.remove(&id)
            && self.dedup.get(&dk) == Some(&id)
        {
            self.dedup.remove(&dk);
        }
    }

    fn remove_pending(&mut self, id: u64, fallback_old: Option<&PendingOperation>) {
        if let Some(entry) = self.pending_by_id.remove(&id) {
            self.pending.remove(&entry);
        } else if let Some(old) = fallback_old {
            self.pending.remove(&pending_entry(old));
        }
    }

    fn upsert_pending(&mut self, op: &PendingOperation, fallback_old: Option<&PendingOperation>) {
        self.remove_pending(op.id, fallback_old);
        let entry = pending_entry(op);
        self.pending.insert(entry);
        self.pending_by_id.insert(op.id, entry);
    }

    fn set_dedup(&mut self, op: &PendingOperation) {
        if !should_squash(op.op_type) {
            return;
        }
        let dk = dedup_key_for(op);
        if let Some(old_id) = self.dedup.insert(dk.clone(), op.id)
            && old_id != op.id
        {
            self.dedup_by_id.remove(&old_id);
        }
        self.dedup_by_id.insert(op.id, dk);
    }

    fn upsert_pending_with_dedup(
        &mut self,
        op: &PendingOperation,
        fallback_old: Option<&PendingOperation>,
    ) {
        self.upsert_pending(op, fallback_old);
        self.set_dedup(op);
    }

    fn remove_pending_and_dedup(&mut self, id: u64, fallback_old: Option<&PendingOperation>) {
        self.remove_pending(id, fallback_old);
        self.remove_dedup(id);
    }

    fn dismiss_dead_letter(&mut self, id: u64) {
        self.dead_letter.remove(&id);
        self.remove_dedup(id);
    }
}

fn indexes() -> &'static RwLock<Indexes> {
    static INSTANCE: OnceLock<RwLock<Indexes>> = OnceLock::new();
    INSTANCE.get_or_init(|| {
        RwLock::new(Indexes {
            pending: BTreeSet::new(),
            pending_by_id: HashMap::new(),
            dead_letter: BTreeSet::new(),
            dedup: HashMap::new(),
            dedup_by_id: HashMap::new(),
        })
    })
}

async fn with_indexes_mut<R>(f: impl FnOnce(&mut Indexes) -> R) -> R {
    let mut idx = indexes().write().await;
    f(&mut idx)
}

fn queue_stale_pending_rewrite(column: u32, key: &[u8], op: &PendingOperation, version: u32) {
    if version >= PENDING_OP_SCHEMA_VERSION {
        return;
    }
    if let Ok(cleaned) = op.to_bytes() {
        enqueue_stale_rewrite(
            PENDING_OPS_TABLE,
            PENDING_OPS_COLS,
            column,
            key.to_vec(),
            cleaned,
            PENDING_OP_TYPE_NAME,
        );
    }
}

/// Rebuild the in-memory indexes by scanning the table store once.
pub async fn init_indexes() -> Result<()> {
    let table = open_table().await?;
    let mut pending = BTreeSet::new();
    let mut pending_by_id = HashMap::new();
    let mut dead_letter = BTreeSet::new();
    let mut dedup = HashMap::new();
    let mut dedup_by_id = HashMap::new();
    let mut max_id = 0u64;
    let mut max_seq = 0u64;

    for k in table.get_keys(COL_PENDING).await? {
        if let Some(id) = key_to_id(&k)
            && let Some(bytes) =
                table_store::load_opt(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_PENDING, &k).await?
            && let Ok((op, version)) = PendingOperation::from_bytes_with_version(&bytes)
        {
            queue_stale_pending_rewrite(COL_PENDING, &k, &op, version);
            max_id = max_id.max(id);
            max_seq = max_seq.max(op.sequence_number);
            let entry = (op.scheduled_at, op.sequence_number, id);
            pending.insert(entry);
            pending_by_id.insert(id, entry);
            if should_squash(op.op_type) {
                let dk = dedup_key_for(&op);
                dedup.insert(dk.clone(), id);
                dedup_by_id.insert(id, dk);
            }
        }
    }
    for k in table.get_keys(COL_DEAD_LETTER).await? {
        if let Some(id) = key_to_id(&k) {
            max_id = max_id.max(id);
            dead_letter.insert(id);
            if let Some(bytes) =
                table_store::load_opt(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_DEAD_LETTER, &k)
                    .await?
                && let Ok((op, version)) = PendingOperation::from_bytes_with_version(&bytes)
            {
                max_seq = max_seq.max(op.sequence_number);
                queue_stale_pending_rewrite(COL_DEAD_LETTER, &k, &op, version);
            }
        }
    }
    drop(table);

    {
        let mut idx = indexes().write().await;
        idx.pending = pending;
        idx.pending_by_id = pending_by_id;
        idx.dead_letter = dead_letter;
        idx.dedup = dedup;
        idx.dedup_by_id = dedup_by_id;
    }
    seed_next_id(max_id.saturating_add(1));
    SEQ_COUNTER.store(max_seq, Ordering::Relaxed);
    refresh_sync_status().await;
    Ok(())
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

async fn open_table() -> Result<Arc<TableDB>> {
    table_store::open_table(PENDING_OPS_TABLE, PENDING_OPS_COLS).await
}

async fn load_pending_opt(id: u64) -> Result<Option<PendingOperation>> {
    let key = id_to_key(id);
    let Some(bytes) =
        table_store::load_opt(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_PENDING, &key).await?
    else {
        return Ok(None);
    };
    Ok(match PendingOperation::from_bytes_with_version(&bytes) {
        Ok((op, version)) => {
            queue_stale_pending_rewrite(COL_PENDING, &key, &op, version);
            Some(op)
        }
        Err(_) => None,
    })
}

async fn load_dead_letter_opt(id: u64) -> Result<Option<PendingOperation>> {
    let key = id_to_key(id);
    let Some(bytes) =
        table_store::load_opt(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_DEAD_LETTER, &key).await?
    else {
        return Ok(None);
    };
    Ok(match PendingOperation::from_bytes_with_version(&bytes) {
        Ok((op, version)) => {
            queue_stale_pending_rewrite(COL_DEAD_LETTER, &key, &op, version);
            Some(op)
        }
        Err(_) => None,
    })
}

async fn store_pending(op: &PendingOperation) -> Result<()> {
    table_store::store(
        PENDING_OPS_TABLE,
        PENDING_OPS_COLS,
        COL_PENDING,
        &id_to_key(op.id),
        &op.to_bytes()?,
    )
    .await
}

async fn store_dead_letter(op: &PendingOperation) -> Result<()> {
    table_store::store(
        PENDING_OPS_TABLE,
        PENDING_OPS_COLS,
        COL_DEAD_LETTER,
        &id_to_key(op.id),
        &op.to_bytes()?,
    )
    .await
}

async fn delete_pending(id: u64) -> Result<()> {
    table_store::delete(
        PENDING_OPS_TABLE,
        PENDING_OPS_COLS,
        COL_PENDING,
        &id_to_key(id),
    )
    .await
}

async fn delete_dead_letter(id: u64) -> Result<()> {
    table_store::delete(
        PENDING_OPS_TABLE,
        PENDING_OPS_COLS,
        COL_DEAD_LETTER,
        &id_to_key(id),
    )
    .await
}

async fn load_ops_by_ids(ids: &[u64], col: u32) -> Result<Vec<PendingOperation>> {
    let table = table_store::Table::open(PENDING_OPS_TABLE, PENDING_OPS_COLS).await?;
    let mut ops = Vec::with_capacity(ids.len());
    for id in ids {
        let key = id.to_le_bytes();
        if let Some(bytes) = table.load_opt(col, &key).await?
            && let Ok((op, version)) = PendingOperation::from_bytes_with_version(&bytes)
        {
            queue_stale_pending_rewrite(col, &key, &op, version);
            ops.push(op);
        }
    }
    Ok(ops)
}

async fn run_transition<F, U>(persist: F, update_indexes: U) -> Result<()>
where
    F: Future<Output = Result<()>>,
    U: FnOnce(&mut Indexes),
{
    persist.await?;
    with_indexes_mut(update_indexes).await;
    Ok(())
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Monotonic sequence counter — seeded from `init_indexes` scan, no `TableDB` I/O.
static SEQ_COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn next_sequence_number() -> u64 {
    SEQ_COUNTER.fetch_add(1, Ordering::Relaxed) + 1
}

pub async fn enqueue(mut op: PendingOperation) -> Result<()> {
    let dedup_key = dedup_key_for(&op);
    let should_squash = should_squash(op.op_type);
    let existing_id = if should_squash {
        let idx = indexes().read().await;
        idx.dedup.get(&dedup_key).copied()
    } else {
        None
    };

    // For squashed ops, replace the existing op in-place (same ID) so we never
    // leave a stale pending row behind.
    if let Some(old_id) = existing_id {
        op.id = old_id;
        if let Some(old_op) = load_pending_opt(old_id).await? {
            op.sequence_number = old_op.sequence_number;
        }
    }

    store_pending(&op).await?;

    with_indexes_mut(|idx| {
        idx.upsert_pending(&op, None);
        if should_squash {
            if let Some(old_id) = idx.dedup.remove(&dedup_key)
                && old_id != op.id
            {
                idx.dedup_by_id.remove(&old_id);
            }
            idx.remove_dedup(op.id);
            idx.set_dedup(&op);
        }
    })
    .await;

    sync_queue::get_sync_queue().notify_enqueue();
    refresh_sync_status().await;
    Ok(())
}

pub async fn update_op(op: PendingOperation) -> Result<()> {
    // Read old op BEFORE acquiring the write lock (avoid I/O inside lock).
    let old_op = load_pending_opt(op.id).await?;

    run_transition(store_pending(&op), |idx| {
        idx.upsert_pending_with_dedup(&op, old_op.as_ref());
    })
    .await?;

    Ok(())
}

pub async fn remove(id: u64) -> Result<()> {
    let old_op = load_pending_opt(id).await?;

    run_transition(delete_pending(id), |idx| {
        idx.remove_pending_and_dedup(id, old_op.as_ref());
    })
    .await?;

    refresh_sync_status().await;
    Ok(())
}

pub async fn move_to_dead_letter(op: PendingOperation) -> Result<()> {
    let id = op.id;
    let entry = pending_entry(&op);
    run_transition(
        async {
            delete_pending(op.id).await?;
            store_dead_letter(&op).await
        },
        move |idx| {
            if let Some(stored) = idx.pending_by_id.remove(&id) {
                idx.pending.remove(&stored);
            } else {
                idx.pending.remove(&entry);
            }
            idx.dead_letter.insert(id);
            idx.remove_dedup(id);
        },
    )
    .await?;

    refresh_sync_status().await;
    Ok(())
}

pub async fn retry_from_dead_letter(id: u64) -> Result<()> {
    if let Some(mut op) = load_dead_letter_opt(id).await? {
        op.attempts = 0;
        op.last_error = String::new();
        let entry = pending_entry(&op);
        let op_type = op.op_type;
        let username = op.username.clone();
        let target_key = op.target_key.as_deref().map(Arc::from);

        run_transition(
            async {
                store_pending(&op).await?;
                delete_dead_letter(id).await
            },
            move |idx| {
                idx.dead_letter.remove(&id);
                idx.pending.insert(entry);
                idx.pending_by_id.insert(id, entry);
                if should_squash(op_type) {
                    let dk = (username, op_type, target_key);
                    if let Some(old_id) = idx.dedup.insert(dk.clone(), id)
                        && old_id != id
                    {
                        idx.dedup_by_id.remove(&old_id);
                    }
                    idx.dedup_by_id.insert(id, dk);
                }
            },
        )
        .await?;
    }

    refresh_sync_status().await;
    crate::sync::queue::notify_sync();
    Ok(())
}

pub async fn dismiss_from_dead_letter(id: u64) -> Result<()> {
    run_transition(delete_dead_letter(id), |idx| idx.dismiss_dead_letter(id)).await?;
    refresh_sync_status().await;
    Ok(())
}

#[allow(clippy::cast_possible_truncation)]
pub async fn count_pending() -> Result<u32> {
    Ok(indexes().read().await.pending.len() as u32)
}

#[allow(clippy::cast_possible_truncation)]
pub async fn count_dead_letter() -> Result<u32> {
    Ok(indexes().read().await.dead_letter.len() as u32)
}

pub async fn list_dead_letter() -> Result<Vec<PendingOperation>> {
    let ids: Vec<u64> = indexes().read().await.dead_letter.iter().copied().collect();
    load_ops_by_ids(&ids, COL_DEAD_LETTER).await
}

pub async fn list_pending() -> Result<Vec<PendingOperation>> {
    let ids: Vec<u64> = indexes()
        .read()
        .await
        .pending
        .iter()
        .map(|(_, _, id)| *id)
        .collect();
    load_ops_by_ids(&ids, COL_PENDING).await
}

/// Returns currently ready pending ops (`scheduled_at <= now`) plus the next
/// wake timestamp for the earliest future-scheduled op, if any.
pub async fn list_ready_pending(now: u64) -> Result<(Vec<PendingOperation>, Option<u64>)> {
    let (ids, next_wake_at) = {
        let idx = indexes().read().await;
        let mut ids = Vec::new();
        let mut next_wake_at = None;
        for (scheduled_at, _, id) in &idx.pending {
            if *scheduled_at > now {
                next_wake_at = Some(*scheduled_at);
                break;
            }
            ids.push(*id);
        }
        drop(idx);
        (ids, next_wake_at)
    };
    Ok((load_ops_by_ids(&ids, COL_PENDING).await?, next_wake_at))
}

/// Returns `true` if this op ID is still the current one for its dedup key.
/// If another op was enqueued (squashing replaced this one), returns `false`.
pub async fn is_current(op: &PendingOperation) -> bool {
    let idx = indexes().read().await;
    let dk = dedup_key_for(op);
    idx.dedup.get(&dk).copied() == Some(op.id)
}
