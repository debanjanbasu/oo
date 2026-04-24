use std::sync::{LazyLock, Mutex, MutexGuard};

use dioxus::logger::tracing::warn;

pub(super) type PendingSlot<T> = LazyLock<Mutex<Option<T>>>;

fn pending_slot_guard<T>(
    slot: &'static PendingSlot<T>,
    slot_name: &'static str,
) -> MutexGuard<'static, Option<T>> {
    match slot.lock() {
        Ok(guard) => guard,
        Err(error) => {
            warn!("{slot_name} lock poisoned, recovering");
            error.into_inner()
        }
    }
}

pub(super) fn stage_pending<T>(slot: &'static PendingSlot<T>, slot_name: &'static str, value: T) {
    *pending_slot_guard(slot, slot_name) = Some(value);
}

pub(super) fn clear_pending<T>(slot: &'static PendingSlot<T>, slot_name: &'static str) {
    *pending_slot_guard(slot, slot_name) = None;
}

pub(super) fn take_pending_if<T>(
    slot: &'static PendingSlot<T>,
    slot_name: &'static str,
    predicate: impl FnOnce(&T) -> bool,
) -> Option<T> {
    let mut guard = pending_slot_guard(slot, slot_name);
    if guard.as_ref().is_some_and(predicate) {
        guard.take()
    } else {
        None
    }
}
