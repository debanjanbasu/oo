use std::{
    collections::HashSet,
    sync::{Mutex, OnceLock, PoisonError},
};

static DELETED_ACCOUNT_TOMBSTONES: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn deleted_account_tombstones() -> &'static Mutex<HashSet<String>> {
    DELETED_ACCOUNT_TOMBSTONES.get_or_init(|| Mutex::new(HashSet::new()))
}

pub(super) fn is_account_deleted(account_id: &str) -> bool {
    !account_id.is_empty()
        && deleted_account_tombstones()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(account_id)
}

/// Mark a local account as deleted so already-loaded queue ops are dropped
/// before they can dispatch any further DHT side effects.
pub fn mark_account_deleted(account_id: &str) {
    if account_id.is_empty() {
        return;
    }
    deleted_account_tombstones()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(account_id.to_string());
}

/// Clear a deleted-account tombstone when that exact account snapshot is
/// intentionally reintroduced to the local device.
pub fn clear_account_deleted(account_id: &str) {
    if account_id.is_empty() {
        return;
    }
    deleted_account_tombstones()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(account_id);
}
