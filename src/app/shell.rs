use crate::{
    FAVICON, FONT_WOFF2, TAILWIND_CSS, THEME,
    app::{
        router::ActiveRouter,
        startup::{hydrate_app_state_signals, run_app_init},
    },
    components::{ActivityBar, ActivityModal, ErrorToast},
    helpers::spawn,
    models::app_state::AppState,
    platform::{deep_link, theme::sync_root_data_theme},
    session::{self, phase::SESSION},
    storage::background_errors::report_nonfatal,
    veilid::core::veilid_shutdown,
};
use dioxus::{core::use_drop, prelude::*};
use veilid_core::VeilidAPIError::NotInitialized;

/// Isolated component so `document::Style` is only created once and never
/// receives "changed props" warnings when the parent `App` re-renders.
#[component]
fn FontFace() -> Element {
    rsx! {
        document::Link {
            rel: "preload",
            href: FONT_WOFF2,
            r#as: "font",
            r#type: "font/woff2",
            crossorigin: "anonymous",
        }
        document::Style {
            "@font-face {{ font-family: 'IBM3270'; font-display: swap; src: url('{FONT_WOFF2}') format('woff2'); }}"
        }
    }
}

#[component]
pub fn App() -> Element {
    let deep_link_refresh = deep_link::use_runtime_refresh_provider();

    #[cfg(any(target_os = "android", target_os = "ios", target_os = "macos"))]
    {
        let mut deep_link_refresh = deep_link_refresh;
        use_future(move || async move {
            loop {
                runtime_nudge_bridge::wait_activity_change().await;
                crate::sync::orchestrator::APP_ACTIVITY_CHANGED.notify_waiters();
                if deep_link::refresh_pending_action_if_empty() {
                    deep_link_refresh
                        .with_mut(|generation| *generation = generation.wrapping_add(1));
                }
            }
        });
    }

    #[cfg(not(any(target_os = "android", target_os = "ios", target_os = "macos")))]
    {
        let _ = deep_link_refresh;
    }

    // Respawn compression workers whenever the user authenticates (including
    // re-login after logout). `use_effect` re-runs when SESSION changes.
    use_effect(move || {
        if SESSION.read().user().is_some() {
            crate::compression::trainer::spawn_trainer();
            crate::compression::recompression::spawn_recompressor();
        }
    });

    // Derive the DaisyUI data-theme value from the THEME signal.
    // "system" → no attribute (CSS prefers-color-scheme handles it).
    let data_theme = use_memo(move || match THEME.read().as_str() {
        "light" => Some("bumblebee"),
        "dark" => Some("bumblebee-dark"),
        _ => None,
    });

    // Sync data-theme onto <html> so fixed-position elements (modals, dialogs)
    // that escape the root div still inherit the correct DaisyUI theme.
    use_effect(move || sync_root_data_theme(data_theme()));

    // Startup initialization runs in the background while routing remains live.
    use_future(move || async move {
        run_app_init().await;
    });

    // Persist theme globally so it survives refresh before login/registration.
    // Skip the first run to avoid clobbering a persisted theme with the
    // default "system" before startup hydration can load saved settings.
    let mut theme_persistence_armed = use_signal(|| false);
    use_effect(move || {
        let theme = THEME.read().clone();
        if !*theme_persistence_armed.peek() {
            theme_persistence_armed.set(true);
            return;
        }
        spawn(async move {
            if let Err(e) = crate::user::store_guest_theme(&theme).await {
                report_nonfatal("main", "Failed to persist guest theme", e);
            }
        });
    });

    // Reactive: re-hydrate AppState when user identity changes (login,
    // logout, PIN gate → admission). Memo deduplicates by username so
    // field-only writes skip re-hydration. Skips the initial hydration
    // (already done inline above) by capturing the startup epoch.
    let startup_epoch = use_hook(session::epoch::current_epoch);
    let identity = use_memo(move || {
        let phase = SESSION.read();
        phase.user().map(|u| (u.username_arc(), u.account_id_arc()))
    });
    use_resource(move || async move {
        let Some((_, account_id)) = identity() else {
            return Ok(());
        };
        let epoch = session::epoch::current_epoch();
        if epoch == startup_epoch {
            return Ok(());
        }
        let state = crate::storage::store_trait::load_local::<AppState>(account_id.as_bytes())
            .await
            .unwrap_or_default();
        if !session::epoch::is_current(epoch) {
            return Ok(());
        }
        hydrate_app_state_signals(&state);
        Ok::<(), anyhow::Error>(())
    });

    use_drop(|| {
        spawn(async {
            match veilid_shutdown().await {
                Ok(()) | Err(NotInitialized) => {}
                Err(e) => report_nonfatal("main", "Veilid shutdown failed", e),
            }
        });
    });

    rsx! {
        meta {
            name: "viewport",
            content: "width=device-width, initial-scale=1.0, maximum-scale=1.0, user-scalable=no, shrink-to-fit=no, viewport-fit=cover",
        }
        document::Link { rel: "icon", href: FAVICON }
        document::Stylesheet { href: TAILWIND_CSS }
        FontFace {}
        div {
            class: "text-xs",
            "data-theme": data_theme,
            ErrorBoundary {
                handle_error: move |error: ErrorContext| rsx! {
                    ErrorToast { error }
                },
                ActiveRouter {}
            }
            ActivityBar {}
            ActivityModal {}
        }
    }
}
