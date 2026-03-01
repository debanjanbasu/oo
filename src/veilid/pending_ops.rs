//! Pending operations queue for offline-first sync.
//!
//! Operations are persisted to TableDB when offline and processed when network
//! becomes available. Failed operations after max retries move to dead-letter queue.

use crate::{
    helpers::sync_status::refresh_sync_status,
    models::pending_operation::PendingOperation,
    veilid::{table_store, veilid_core::get_veilid_api},
};
use anyhow::Result;
use dioxus::logger::tracing::warn;
use veilid_core::TableDB;

const PENDING_OPS_TABLE: &str = "oo_pending_ops";
const PENDING_OPS_COLS: u32 = 2;
const COL_PENDING: u32 = 0;
const COL_DEAD_LETTER: u32 = 1;

const MAX_RETRIES: u8 = 5;

async fn open_table() -> Result<TableDB> {
    let api = get_veilid_api().await?;
    Ok(api.table_store()?.open(PENDING_OPS_TABLE, PENDING_OPS_COLS).await?)
}

pub async fn enqueue(op: PendingOperation) -> Result<()> {
    let key = op.id.to_le_bytes();
    let value = op.to_bytes()?;
    table_store::store(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_PENDING, &key, &value).await?;
    
    refresh_sync_status().await;
    
    Ok(())
}

pub async fn peek_batch(n: usize) -> Result<Vec<PendingOperation>> {
    let table = open_table().await?;
    let mut ops = Vec::with_capacity(n);
    let mut count = 0;
    
    for i in 0..u32::MAX {
        if count >= n {
            break;
        }
        let key = i.to_le_bytes();
        if let Some(bytes) = table.load(COL_PENDING, &key).await? {
            if let Ok(op) = PendingOperation::from_bytes(&bytes) {
                ops.push(op);
                count += 1;
            }
        }
    }
    
    Ok(ops)
}

pub async fn peek_all() -> Result<Vec<PendingOperation>> {
    let table = open_table().await?;
    let mut ops = Vec::new();
    
    for i in 0..u32::MAX {
        let key = i.to_le_bytes();
        if let Some(bytes) = table.load(COL_PENDING, &key).await? {
            if let Ok(op) = PendingOperation::from_bytes(&bytes) {
                ops.push(op);
            }
        } else {
            break;
        }
    }
    
    Ok(ops)
}

pub async fn remove(id: u64) -> Result<()> {
    let key = id.to_le_bytes();
    table_store::delete(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_PENDING, &key).await?;
    refresh_sync_status().await;
    Ok(())
}

pub async fn mark_failed(id: u64, error: &str) -> Result<()> {
    let key = id.to_le_bytes();
    let table = open_table().await?;
    
    if let Some(bytes) = table.load(COL_PENDING, &key).await? {
        let mut op = PendingOperation::from_bytes(&bytes)?;
        op.retry_count += 1;
        op.last_error = Some(error.to_string());
        
        let updated = op.to_bytes()?;
        table.store(COL_PENDING, &key, &updated).await?;
    }
    
    refresh_sync_status().await;
    Ok(())
}

pub async fn move_to_dead_letter(op: PendingOperation) -> Result<()> {
    let key = op.id.to_le_bytes();
    let value = op.to_bytes()?;
    
    table_store::delete(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_PENDING, &key).await?;
    table_store::store(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_DEAD_LETTER, &key, &value).await?;
    
    refresh_sync_status().await;
    Ok(())
}

pub async fn retry_from_dead_letter(id: u64) -> Result<()> {
    let key = id.to_le_bytes();
    let table = open_table().await?;
    
    if let Some(bytes) = table.load(COL_DEAD_LETTER, &key).await? {
        let mut op = PendingOperation::from_bytes(&bytes)?;
        op.retry_count = 0;
        op.last_error = None;
        
        let updated = op.to_bytes()?;
        table.store(COL_PENDING, &key, &updated).await?;
        table.delete(COL_DEAD_LETTER, &key).await?;
    }
    
    refresh_sync_status().await;
    
    Ok(())
}

pub async fn dismiss_from_dead_letter(id: u64) -> Result<()> {
    let key = id.to_le_bytes();
    table_store::delete(PENDING_OPS_TABLE, PENDING_OPS_COLS, COL_DEAD_LETTER, &key).await?;
    refresh_sync_status().await;
    Ok(())
}

pub async fn count_pending() -> Result<u32> {
    let table = open_table().await?;
    let mut count = 0u32;
    
    for i in 0..u32::MAX {
        let key = i.to_le_bytes();
        match table.load(COL_PENDING, &key).await {
            Ok(Some(_)) => count += 1,
            Ok(None) => break,
            Err(e) => {
                warn!("Error counting pending ops: {}", e);
                break;
            }
        }
    }
    
    Ok(count)
}

pub async fn count_dead_letter() -> Result<u32> {
    let table = open_table().await?;
    let mut count = 0u32;
    
    for i in 0..u32::MAX {
        let key = i.to_le_bytes();
        match table.load(COL_DEAD_LETTER, &key).await {
            Ok(Some(_)) => count += 1,
            Ok(None) => break,
            Err(e) => {
                warn!("Error counting dead letter: {}", e);
                break;
            }
        }
    }
    
    Ok(count)
}

pub async fn list_dead_letter() -> Result<Vec<PendingOperation>> {
    let table = open_table().await?;
    let mut ops = Vec::new();
    
    for i in 0..u32::MAX {
        let key = i.to_le_bytes();
        if let Some(bytes) = table.load(COL_DEAD_LETTER, &key).await? {
            if let Ok(op) = PendingOperation::from_bytes(&bytes) {
                ops.push(op);
            }
        } else {
            break;
        }
    }
    
    Ok(ops)
}

pub const fn max_retries() -> u8 {
    MAX_RETRIES
}
