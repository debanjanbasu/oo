//! Pending operations queue for offline-first sync.
//!
//! Operations are persisted to `TableDB` when offline and processed when network
//! becomes available. Failed operations after max retries move to dead-letter queue.
//!
//! Two in-memory `BTreeSet<u64>` indexes (pending + dead-letter) are kept behind a
//! `tokio::sync::RwLock` so that count / peek / list are O(1) or O(k) instead of
//! scanning from key 0 → `u32::MAX`.

use std::{
    collections::{BTreeSet, HashMap},
    sync::OnceLock,
};

use anyhow::Result;
use tokio::sync::RwLock;
use veilid_core::TableDB;

use crate::{
    helpers::sync_status::refresh_sync_status,
    models::pending_operation::{OpType, PendingOperation},
    veilid::{sync_queue, table_store, veilid_core::get_veilid_api},
};

const PENDING_OPS_TABLE: &str = "oo_pending_ops";
const PENDING_OPS_COLS: u32 = 2;
const COL_PENDING: u32 = 0;
const COL_DEAD_LETTER: u32 = 1;

#[allow(dead_code)]
const MAX_RETRIES: u8 = 5;

// ---------------------------------------------------------------------------
// In-memory key indexes
// ---------------------------------------------------------------------------

struct Indexes {
    pending: BTreeSet<u64>,
    dead_letter: BTreeSet<u64>,
    /// Maps (username, `OpType`) → id for dedup on enqueue.
    dedup: HashMap<(String, OpType), u64>,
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
/// Must be called at startup before any other public function.
pub async fn init_indexes() -> Result<()> {
    let table = open_table().await?;

    let mut pending = BTreeSet::new();
    let mut dead_letter = BTreeSet::new();
    let mut dedup = HashMap::new();

    for col in [COL_PENDING, COL_DEAD_LETTER] {
        let set = if col == COL_PENDING {
            &mut pending
        } else {
            &mut dead_letter
        };
        let keys = table.get_keys(col).await?;
        for k in keys {
            if k.len() == 8 {
                let id = u64::from_le_bytes([k[0], k[1], k[2], k[3], k[4], k[5], k[6], k[7]]);
                set.insert(id);
                // Build dedup map for pending ops
                if col == COL_PENDING
                    && let Some(bytes) = table_store::load_opt(PENDING_OPS_TABLE, PENDING_OPS_COLS, col, &k).await?
                    && let Ok(op) = PendingOperation::from_bytes(&bytes)
                {
                    dedup.insert((op.username.clone(), op.op_type), id);
                }
            }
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
    let api = get_veilid_api().await?;
    Ok(api.table_store()?.open(PENDING_OPS_TABLE, PENDING_OPS_COLS).await?)
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

pub async fn enqueue(op: PendingOperation) -> Result<()> {
    let dedup_key = (op.username.clone(), op.op_type);

    // Replace existing op with same (username, op_type) to avoid redundant syncs
    {
        let mut idx = indexes().write().await;
        if let Some(old_id) = idx.dedup.remove(&dedup_key) {
            let old_key = old_id.to_le_bytes();
            table_store::delete(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_PENDING, &old_key).await?;
            idx.pending.remove(&old_id);
        }
    }

    let key = op.id.to_le_bytes();
    let value = op.to_bytes()?;
    table_store::store(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_PENDING, &key, &value).await?;

    {
        let mut idx = indexes().write().await;
        idx.pending.insert(op.id);
        idx.dedup.insert(dedup_key, op.id);
    }

    sync_queue::get_sync_queue().await.notify_enqueue();
    refresh_sync_status().await;
    Ok(())
}

pub async fn peek_batch(n: usize) -> Result<Vec<PendingOperation>> {
    let ids: Vec<u64> = indexes()
        .read()
        .await
        .pending
        .iter()
        .take(n)
        .copied()
        .collect();

    let mut ops = Vec::with_capacity(ids.len());
    for id in ids {
        let key = id.to_le_bytes();
        if let Some(bytes) = table_store::load_opt(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_PENDING, &key).await?
            && let Ok(op) = PendingOperation::from_bytes(&bytes)
        {
            ops.push(op);
        }
    }
    Ok(ops)
}

#[allow(dead_code)]
pub async fn peek_all() -> Result<Vec<PendingOperation>> {
    let ids: Vec<u64> = indexes().read().await.pending.iter().copied().collect();

    let mut ops = Vec::with_capacity(ids.len());
    for id in ids {
        let key = id.to_le_bytes();
        if let Some(bytes) = table_store::load_opt(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_PENDING, &key).await?
            && let Ok(op) = PendingOperation::from_bytes(&bytes)
        {
            ops.push(op);
        }
    }
    Ok(ops)
}

pub async fn remove(id: u64) -> Result<()> {
    let key = id.to_le_bytes();
    // Load the op to clean the dedup index before deleting
    if let Some(bytes) = table_store::load_opt(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_PENDING, &key).await? {
        if let Ok(op) = PendingOperation::from_bytes(&bytes) {
            let mut idx = indexes().write().await;
            idx.pending.remove(&id);
            // Only remove dedup entry if it still points to this id
            if idx.dedup.get(&(op.username.clone(), op.op_type)) == Some(&id) {
                idx.dedup.remove(&(op.username, op.op_type));
            }
        }
    } else {
        indexes().write().await.pending.remove(&id);
    }
    table_store::delete(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_PENDING, &key).await?;

    refresh_sync_status().await;
    Ok(())
}

pub async fn mark_failed(id: u64, error: &str) -> Result<()> {
    let key = id.to_le_bytes();

    if let Some(bytes) = table_store::load_opt(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_PENDING, &key).await? {
        let mut op = PendingOperation::from_bytes(&bytes)?;
        op.retry_count += 1;
        op.last_error = Some(error.to_string());

        let updated = op.to_bytes()?;
        table_store::store(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_PENDING, &key, &updated).await?;
    }

    refresh_sync_status().await;
    Ok(())
}

#[allow(dead_code)]
pub async fn move_to_dead_letter(op: PendingOperation) -> Result<()> {
    let key = op.id.to_le_bytes();
    let value = op.to_bytes()?;

    table_store::delete(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_PENDING, &key).await?;
    table_store::store(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_DEAD_LETTER, &key, &value).await?;

    {
        let mut idx = indexes().write().await;
        idx.pending.remove(&op.id);
        idx.dead_letter.insert(op.id);
        // Clean dedup if this op was the latest for its key
        if idx.dedup.get(&(op.username.clone(), op.op_type)) == Some(&op.id) {
            idx.dedup.remove(&(op.username, op.op_type));
        }
    }

    refresh_sync_status().await;
    Ok(())
}

pub async fn retry_from_dead_letter(id: u64) -> Result<()> {
    let key = id.to_le_bytes();

    if let Some(bytes) = table_store::load_opt(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_DEAD_LETTER, &key).await? {
        let mut op = PendingOperation::from_bytes(&bytes)?;
        op.retry_count = 0;
        op.last_error = None;

        let updated = op.to_bytes()?;
        table_store::store(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_PENDING, &key, &updated).await?;
        table_store::delete(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_DEAD_LETTER, &key).await?;

        let mut idx = indexes().write().await;
        idx.dead_letter.remove(&id);
        idx.pending.insert(id);
    }

    refresh_sync_status().await;
    Ok(())
}

pub async fn dismiss_from_dead_letter(id: u64) -> Result<()> {
    let key = id.to_le_bytes();
    table_store::delete(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_DEAD_LETTER, &key).await?;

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

    let mut ops = Vec::with_capacity(ids.len());
    for id in ids {
        let key = id.to_le_bytes();
        if let Some(bytes) = table_store::load_opt(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_DEAD_LETTER, &key).await?
            && let Ok(op) = PendingOperation::from_bytes(&bytes)
        {
            ops.push(op);
        }
    }
    Ok(ops)
}

#[allow(dead_code)]
pub const fn max_retries() -> u8 {
    MAX_RETRIES
}
