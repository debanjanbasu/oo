use std::sync::atomic::{AtomicU64, Ordering};

use dioxus::prelude::*;

use crate::{
    CONVERSATION_META,
    chat::manager::{unwatch_conversation, watch_conversation},
    helpers::spawn,
};

static WATCH_GENERATION: AtomicU64 = AtomicU64::new(0);

pub(super) fn use_watch_lifecycle(key_memo: Memo<String>) {
    let mut prev_watched_key = use_signal(|| Option::<String>::None);
    use_effect(move || {
        let key = key_memo();
        let old = prev_watched_key.replace(Some(key.clone()));
        let generation = WATCH_GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
        spawn(async move {
            if let Some(old) = old {
                CONVERSATION_META.write().remove(old.as_str());
                unwatch_conversation(&old).await;
            }
            if WATCH_GENERATION.load(Ordering::Relaxed) == generation {
                watch_conversation(&key).await;
            }
        });
    });

    use_drop(move || {
        WATCH_GENERATION.fetch_add(1, Ordering::Relaxed);
        if let Some(key) = prev_watched_key.peek().clone() {
            CONVERSATION_META.write().remove(key.as_str());
            spawn(async move {
                unwatch_conversation(&key).await;
            });
        }
    });
}
