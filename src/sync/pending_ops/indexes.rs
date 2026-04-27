//! In-memory key indexes for pending operations and dead-letter queue.

use std::{
    collections::{BTreeSet, HashMap},
    sync::{Arc, OnceLock},
};

use tokio::sync::RwLock;

use crate::models::pending_operation::{OpType, PendingOperation};

/// Dedup key: `(username, op_type, target_key)`. The optional `target_key`
/// prevents conversation ops for different records from squashing each other.
pub(super) type DedupKey = (Arc<str>, OpType, Option<Arc<str>>);

pub(super) fn dedup_key_for(op: &PendingOperation) -> DedupKey {
    (
        op.username.clone(),
        op.op_type,
        op.target_key.as_deref().map(Arc::from),
    )
}

pub(super) fn should_squash(op_type: OpType) -> bool {
    op_type != OpType::Chat
}

pub(super) const fn pending_entry(op: &PendingOperation) -> (u64, u64, u64) {
    (op.scheduled_at, op.sequence_number, op.id)
}

fn insert_username_id(index: &mut HashMap<Arc<str>, BTreeSet<u64>>, username: &Arc<str>, id: u64) {
    index.entry(username.clone()).or_default().insert(id);
}

fn remove_username_id(index: &mut HashMap<Arc<str>, BTreeSet<u64>>, username: &str, id: u64) {
    let empty = index.get_mut(username).is_some_and(|ids| {
        ids.remove(&id);
        ids.is_empty()
    });
    if empty {
        index.remove(username);
    }
}

// ── Pending lane ────────────────────────────────────────────────────────

/// Indexes for the pending operations lane.
#[derive(Default)]
pub(super) struct PendingLane {
    /// Pending operations sorted by (`scheduled_at`, `sequence_number`, id).
    /// Ready ops (`scheduled_at=0`) always sort before future-scheduled ones.
    pub(super) entries: BTreeSet<(u64, u64, u64)>,
    /// O(1) lookup from op id -> pending index entry.
    pub(super) by_id: HashMap<u64, (u64, u64, u64)>,
    /// Username -> pending op ids for account cleanup without full-table scans.
    by_username: HashMap<Arc<str>, BTreeSet<u64>>,
    /// Reverse username lookup for O(1) pending cleanup.
    username_by_id: HashMap<u64, Arc<str>>,
}

impl PendingLane {
    pub(super) fn ids_for_user(&self, username: &str) -> Vec<u64> {
        self.by_username
            .get(username)
            .map_or_else(Vec::new, |ids| ids.iter().copied().collect())
    }

    pub(super) fn remove(&mut self, id: u64, fallback_old: Option<&PendingOperation>) {
        if let Some(entry) = self.by_id.remove(&id) {
            self.entries.remove(&entry);
        } else if let Some(old) = fallback_old {
            self.entries.remove(&pending_entry(old));
        }

        if let Some(username) = self.username_by_id.remove(&id) {
            remove_username_id(&mut self.by_username, username.as_ref(), id);
        } else if let Some(old) = fallback_old {
            remove_username_id(&mut self.by_username, old.username.as_ref(), id);
        }
    }

    pub(super) fn upsert(&mut self, op: &PendingOperation, fallback_old: Option<&PendingOperation>) {
        self.remove(op.id, fallback_old);
        let entry = pending_entry(op);
        self.entries.insert(entry);
        self.by_id.insert(op.id, entry);
        self.username_by_id.insert(op.id, op.username.clone());
        insert_username_id(&mut self.by_username, &op.username, op.id);
    }
}

// ── Dead-letter lane ────────────────────────────────────────────────────

/// Indexes for the dead-letter queue lane.
#[derive(Default)]
pub(super) struct DeadLetterLane {
    /// Dead-letter op ids.
    pub(super) entries: BTreeSet<u64>,
    /// Username -> dead-letter op ids for account cleanup without full-table scans.
    by_username: HashMap<Arc<str>, BTreeSet<u64>>,
    /// Reverse username lookup for O(1) dead-letter cleanup.
    username_by_id: HashMap<u64, Arc<str>>,
}

impl DeadLetterLane {
    pub(super) fn ids_for_user(&self, username: &str) -> Vec<u64> {
        self.by_username
            .get(username)
            .map_or_else(Vec::new, |ids| ids.iter().copied().collect())
    }

    pub(super) fn insert(&mut self, op: &PendingOperation) {
        self.entries.insert(op.id);
        self.username_by_id.insert(op.id, op.username.clone());
        insert_username_id(&mut self.by_username, &op.username, op.id);
    }

    pub(super) fn remove(&mut self, id: u64, fallback_old: Option<&PendingOperation>) {
        self.entries.remove(&id);
        if let Some(username) = self.username_by_id.remove(&id) {
            remove_username_id(&mut self.by_username, username.as_ref(), id);
        } else if let Some(old) = fallback_old {
            remove_username_id(&mut self.by_username, old.username.as_ref(), id);
        }
    }
}

// ── Indexes coordinator ─────────────────────────────────────────────────

#[derive(Default)]
pub(super) struct Indexes {
    pub(super) pending: PendingLane,
    pub(super) dead_letter: DeadLetterLane,
    /// Maps `(username, OpType, target_key)` → id for dedup on enqueue.
    pub(super) dedup: HashMap<DedupKey, u64>,
    /// Reverse index for O(1) dedup cleanup on remove/retry/dead-letter transitions.
    pub(super) dedup_by_id: HashMap<u64, DedupKey>,
}

impl Indexes {
    pub(super) fn pending_ids_for_user(&self, username: &str) -> Vec<u64> {
        self.pending.ids_for_user(username)
    }

    pub(super) fn dead_letter_ids_for_user(&self, username: &str) -> Vec<u64> {
        self.dead_letter.ids_for_user(username)
    }

    pub(super) fn remove_dedup(&mut self, id: u64) {
        if let Some(dk) = self.dedup_by_id.remove(&id)
            && self.dedup.get(&dk) == Some(&id)
        {
            self.dedup.remove(&dk);
        }
    }

    pub(super) fn remove_pending(&mut self, id: u64, fallback_old: Option<&PendingOperation>) {
        self.pending.remove(id, fallback_old);
    }

    pub(super) fn upsert_pending(
        &mut self,
        op: &PendingOperation,
        fallback_old: Option<&PendingOperation>,
    ) {
        self.pending.upsert(op, fallback_old);
    }

    pub(super) fn insert_dead_letter(&mut self, op: &PendingOperation) {
        self.dead_letter.insert(op);
    }

    pub(super) fn remove_dead_letter(&mut self, id: u64, fallback_old: Option<&PendingOperation>) {
        self.dead_letter.remove(id, fallback_old);
    }

    pub(super) fn set_dedup(&mut self, op: &PendingOperation) {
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

    pub(super) fn remove_pending_and_dedup(
        &mut self,
        id: u64,
        fallback_old: Option<&PendingOperation>,
    ) {
        self.remove_pending(id, fallback_old);
        self.remove_dedup(id);
    }

    pub(super) fn dismiss_dead_letter(&mut self, id: u64) {
        self.remove_dead_letter(id, None);
        self.remove_dedup(id);
    }
}

pub(super) fn indexes() -> &'static RwLock<Indexes> {
    static INSTANCE: OnceLock<RwLock<Indexes>> = OnceLock::new();
    INSTANCE.get_or_init(|| RwLock::new(Indexes::default()))
}

pub(super) async fn with_indexes_mut<R>(f: impl FnOnce(&mut Indexes) -> R) -> R {
    let mut idx = indexes().write().await;
    f(&mut idx)
}
