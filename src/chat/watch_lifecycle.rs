use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
};

use dioxus::prelude::*;

use crate::{
    chat::{
        conversation,
        manager::{unwatch_conversation_if_current, watch_conversation_if_current},
    },
    helpers::spawn,
    session::epoch as session,
};

static WATCH_GENERATIONS: LazyLock<Mutex<HashMap<String, u64>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

#[allow(clippy::significant_drop_tightening)]
fn bump_generation(key: &str) -> u64 {
    let mut map = WATCH_GENERATIONS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let val = map.entry(key.to_owned()).or_insert(0);
    *val = val.wrapping_add(1);
    *val
}

#[allow(clippy::significant_drop_tightening)]
fn current_generation(key: &str) -> u64 {
    let map = WATCH_GENERATIONS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    map.get(key).copied().unwrap_or(0)
}

pub(super) fn use_watch_lifecycle(key_memo: Memo<String>) {
    let session_guard = session::SessionGuard::capture();
    let effect_guard = session_guard.clone();
    let drop_guard = session_guard;
    let mut prev_watched_key = use_signal(|| Option::<String>::None);
    use_effect(move || {
        let key = key_memo();
        let old = prev_watched_key.replace(Some(key.clone()));
        if old.as_deref() == Some(key.as_str()) {
            return;
        }
        let generation = bump_generation(&key);
        if let Some(old_key) = old.as_deref() {
            bump_generation(old_key);
        }
        let guard = effect_guard.clone();
        spawn(async move {
            if !guard.is_current() {
                return;
            }
            if let Some(old) = old {
                conversation::clear_meta_entry(&old);
                unwatch_conversation_if_current(&old, &guard).await;
            }
            if guard.is_current() && current_generation(&key) == generation {
                watch_conversation_if_current(&key, &guard).await;
            }
        });
    });

    use_drop(move || {
        if let Some(key) = prev_watched_key.peek().clone() {
            let guard = drop_guard.clone();
            bump_generation(&key);
            if guard.is_current() {
                conversation::clear_meta_entry(&key);
            }
            spawn(async move {
                unwatch_conversation_if_current(&key, &guard).await;
            });
        }
    });
}
