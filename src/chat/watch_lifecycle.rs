use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
};

use dioxus::prelude::*;

use crate::{
    CONVERSATION_META,
    chat::manager::{unwatch_conversation, watch_conversation},
    helpers::spawn,
};

static WATCH_GENERATIONS: LazyLock<Mutex<HashMap<String, u64>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

#[allow(clippy::significant_drop_tightening)]
fn bump_generation(key: &str) -> u64 {
    let mut map = WATCH_GENERATIONS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let val = map.entry(key.to_owned()).or_insert(0);
    *val = val.wrapping_add(1);
    *val
}

#[allow(clippy::significant_drop_tightening)]
fn current_generation(key: &str) -> u64 {
    let map = WATCH_GENERATIONS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    map.get(key).copied().unwrap_or(0)
}

pub(super) fn use_watch_lifecycle(key_memo: Memo<String>) {
    let mut prev_watched_key = use_signal(|| Option::<String>::None);
    use_effect(move || {
        let key = key_memo();
        let old = prev_watched_key.replace(Some(key.clone()));
        let generation = bump_generation(&key);
        spawn(async move {
            if let Some(old) = old {
                CONVERSATION_META.write().remove(old.as_str());
                unwatch_conversation(&old).await;
            }
            if current_generation(&key) == generation {
                watch_conversation(&key).await;
            }
        });
    });

    use_drop(move || {
        if let Some(key) = prev_watched_key.peek().clone() {
            bump_generation(&key);
            CONVERSATION_META.write().remove(key.as_str());
            spawn(async move {
                unwatch_conversation(&key).await;
            });
        }
    });
}
