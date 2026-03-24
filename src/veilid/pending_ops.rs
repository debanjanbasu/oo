//! Pending operations queue for offline-first sync.
//!
//! Operations are persisted to `TableDB` when offline and processed when network
//! becomes available. Failed operations after max retries move to dead-letter queue.

use std::{
    collections::{BTreeSet, HashMap},
    sync::{Arc, OnceLock},
};

use anyhow::Result;
use tokio::sync::{Mutex, RwLock};
use veilid_core::TableDB;

use crate::{
    helpers::sync_status::refresh_sync_status,
    models::pending_operation::{OpType, PendingOperation},
    veilid::{sync_queue, table_store},
};

pub const PENDING_OPS_TABLE: &str = "oo_pending_ops";
pub const PENDING_OPS_COLS: u32 = 2;
pub const COL_PENDING: u32 = 0;
pub const COL_DEAD_LETTER: u32 = 1;

pub const MAX_RETRIES: u8 = 5;

// ---------------------------------------------------------------------------
// Key helpers
// ---------------------------------------------------------------------------

pub const fn id_to_key(id: u64) -> [u8; 8] {
    id.to_le_bytes()
}

pub fn key_to_id(key: &[u8]) -> Option<u64> {
    if key.len() == 8 {
        Some(u64::from_le_bytes([key[0], key[1], key[2], key[3], key[4], key[5], key[6], key[7]]))
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// In-memory key indexes
// ---------------------------------------------------------------------------

struct Indexes {
    /// Pending operations sorted by (`scheduled_at`, `sequence_number`, id).
    /// Ready ops (`scheduled_at=0`) always sort before future-scheduled ones,
    /// preventing a failed op from blocking later ready ops.
    pending: BTreeSet<(u64, u64, u64)>,
    dead_letter: BTreeSet<u64>,
    /// Maps (username, `OpType`) → id for dedup on enqueue.
    dedup: HashMap<(Arc<str>, OpType), u64>,
}

fn indexes() -> &'static RwLock<Indexes> {
    static INSTANCE: OnceLock<RwLock<Indexes>> = OnceLock::new();
    INSTANCE.get_or_init(|| {
        RwLock::new(Indexes {
            pending: BTreeSet::new(),
            dead_letter: BTreeSet::new(),
            dedup: HashMap::new(),
        })
    })
}

/// Rebuild the in-memory indexes by scanning the table store once.
pub async fn init_indexes() -> Result<()> {
    let table = open_table().await?;
    let mut pending = BTreeSet::new();
    let mut dead_letter = BTreeSet::new();
    let mut dedup = HashMap::new();

    for k in table.get_keys(COL_PENDING).await? {
        if let Some(id) = key_to_id(&k)
            && let Some(bytes) = table_store::load_opt(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_PENDING, &k).await?
            && let Ok(op) = PendingOperation::from_bytes(&bytes)
        {
            pending.insert((op.scheduled_at, op.sequence_number, id));
            dedup.insert((op.username.clone(), op.op_type), id);
        }
    }
    for k in table.get_keys(COL_DEAD_LETTER).await? {
        if let Some(id) = key_to_id(&k) {
            dead_letter.insert(id);
        }
    }
    drop(table);

    {
        let mut idx = indexes().write().await;
        idx.pending = pending;
        idx.dead_letter = dead_letter;
        idx.dedup = dedup;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

async fn open_table() -> Result<TableDB> {
    table_store::open_table(PENDING_OPS_TABLE, PENDING_OPS_COLS).await
}

async fn load_ops_by_ids(ids: &[u64], col: u32) -> Result<Vec<PendingOperation>> {
    let mut ops = Vec::with_capacity(ids.len());
    for id in ids {
        let key = id.to_le_bytes();
        if let Some(bytes) = table_store::load_opt(PENDING_OPS_TABLE, PENDING_OPS_COLS, col, &key).await?
            && let Ok(op) = PendingOperation::from_bytes(&bytes)
        {
            ops.push(op);
        }
    }
    Ok(ops)
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Mutex protecting the read-modify-write of the sequence counter.
fn seq_mutex() -> &'static Mutex<()> {
    static INSTANCE: OnceLock<Mutex<()>> = OnceLock::new();
    INSTANCE.get_or_init(|| Mutex::new(()))
}

pub async fn next_sequence_number() -> Result<u64> {
    let _guard = seq_mutex().lock().await;
    let table = open_table().await?;
    let key = b"last_seq";
    let current = table.load(COL_PENDING, key).await?.map_or(0, |b| {
        <[u8; 8]>::try_from(b.as_slice())
            .map_or(0, u64::from_le_bytes)
    });
    
    let next = current + 1;
    table.store(COL_PENDING, key, &next.to_le_bytes()).await?;
    Ok(next)
}

pub async fn enqueue(mut op: PendingOperation) -> Result<()> {
    let dedup_key = (op.username.clone(), op.op_type); // Arc clone — O(1)
    let should_squash = op.op_type != OpType::Chat;

    // Replace existing op with same (username, op_type) to avoid redundant syncs (squashing)
    if should_squash {
        let mut idx = indexes().write().await;
        if let Some(old_id) = idx.dedup.remove(&dedup_key) {
            // Find the existing entry by id and remove it
            let old_entry = idx.pending.iter()
                .find(|(_, _, id)| *id == old_id)
                .copied();
            if let Some(entry) = old_entry {
                op.sequence_number = entry.1;
                idx.pending.remove(&entry);
            }
            drop(idx);
            table_store::delete(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_PENDING, &id_to_key(old_id)).await?;
        }
    }

    let key = id_to_key(op.id);
    let value = op.to_bytes()?;
    table_store::store(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_PENDING, &key, &value).await?;

    {
        let mut idx = indexes().write().await;
        idx.pending.insert((op.scheduled_at, op.sequence_number, op.id));
        idx.dedup.insert(dedup_key, op.id);
    }

    sync_queue::get_sync_queue().await.notify_enqueue();
    refresh_sync_status().await;
    Ok(())
}

pub async fn next_op() -> Result<Option<PendingOperation>> {
    let id = {
        let idx = indexes().read().await;
        idx.pending.iter().next().map(|(_, _, id)| *id)
    };
    
    if let Some(id) = id {
        let key = id_to_key(id);
        if let Some(bytes) = table_store::load_opt(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_PENDING, &key).await? {
            return Ok(Some(PendingOperation::from_bytes(&bytes)?));
        }
    }
    Ok(None)
}

pub async fn update_op(op: PendingOperation) -> Result<()> {
    let key = id_to_key(op.id);
    let value = op.to_bytes()?;

    // Read old op BEFORE acquiring the write lock (avoid I/O inside lock)
    let old_op = table_store::load_opt(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_PENDING, &key).await?
        .and_then(|b| PendingOperation::from_bytes(&b).ok());

    // Update the in-memory index: remove old entry, insert with new sort key.
    {
        let mut idx = indexes().write().await;
        if let Some(ref old) = old_op {
            idx.pending.remove(&(old.scheduled_at, old.sequence_number, op.id));
        }
        idx.pending.insert((op.scheduled_at, op.sequence_number, op.id));
    }

    table_store::store(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_PENDING, &key, &value).await?;
    Ok(())
}

pub async fn remove(id: u64) -> Result<()> {
    let key = id_to_key(id);
    
    let old_op = table_store::load_opt(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_PENDING, &key).await?
        .and_then(|bytes| PendingOperation::from_bytes(&bytes).ok());

    table_store::delete(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_PENDING, &key).await?;

    {
        let mut idx = indexes().write().await;
        if let Some(ref op) = old_op {
            idx.pending.remove(&(op.scheduled_at, op.sequence_number, id));
            let dk = (op.username.clone(), op.op_type);
            if idx.dedup.get(&dk) == Some(&id) {
                idx.dedup.remove(&dk);
            }
        }
    }

    refresh_sync_status().await;
    Ok(())
}

pub async fn move_to_dead_letter(op: PendingOperation) -> Result<()> {
    let key = id_to_key(op.id);
    let value = op.to_bytes()?;

    table_store::delete(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_PENDING, &key).await?;
    table_store::store(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_DEAD_LETTER, &key, &value).await?;

    {
        let mut idx = indexes().write().await;
        idx.pending.remove(&(op.scheduled_at, op.sequence_number, op.id));
        idx.dead_letter.insert(op.id);
        if idx.dedup.get(&(op.username.clone(), op.op_type)) == Some(&op.id) {
            let _ = idx.dedup.remove(&(op.username, op.op_type));
        }
    }

    refresh_sync_status().await;
    Ok(())
}

pub async fn retry_from_dead_letter(id: u64) -> Result<()> {
    let key = id_to_key(id);

    if let Some(bytes) = table_store::load_opt(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_DEAD_LETTER, &key).await? {
        let mut op = PendingOperation::from_bytes(&bytes)?;
        op.attempts = 0;
        op.last_error = String::new();

        let updated = op.to_bytes()?;
        table_store::store(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_PENDING, &key, &updated).await?;
        table_store::delete(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_DEAD_LETTER, &key).await?;

        let mut idx = indexes().write().await;
        idx.dead_letter.remove(&id);
        idx.pending.insert((op.scheduled_at, op.sequence_number, id));
    }

    refresh_sync_status().await;
    Ok(())
}

pub async fn dismiss_from_dead_letter(id: u64) -> Result<()> {
    table_store::delete(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_DEAD_LETTER, &id_to_key(id)).await?;
    indexes().write().await.dead_letter.remove(&id);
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
    let ids: Vec<u64> = indexes().read().await.pending.iter().map(|(_, _, id)| *id).collect();
    load_ops_by_ids(&ids, COL_PENDING).await
}

/// Returns `true` if this op ID is still the current one for its (username, `op_type`).
/// If another op was enqueued (squashing replaced this one), returns `false`.
pub async fn is_current(id: u64, username: &str, op_type: OpType) -> bool {
    let idx = indexes().read().await;
    let key: Arc<str> = Arc::from(username);
    idx.dedup.get(&(key, op_type)) == Some(&id)
}
