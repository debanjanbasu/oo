use dioxus::prelude::*;

use crate::{
    chat::manager::{unwatch_conversation, watch_conversation},
    helpers::spawn,
    CONVERSATION_META,
};

pub(super) fn use_watch_lifecycle(key_memo: Memo<String>) {
    let mut prev_watched_key = use_signal(|| Option::<String>::None);
    use_effect(move || {
        let key = key_memo();
        let old = prev_watched_key.replace(Some(key.clone()));
        spawn(async move {
            if let Some(old) = old {
                CONVERSATION_META.write().remove(old.as_str());
                unwatch_conversation(&old).await;
            }
            watch_conversation(&key).await;
        });
    });

    use_drop(move || {
        if let Some(key) = prev_watched_key.peek().clone() {
            CONVERSATION_META.write().remove(key.as_str());
            spawn(async move {
                unwatch_conversation(&key).await;
            });
        }
    });
}
