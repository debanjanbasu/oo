//! Reusable theme dropdown selector.

use crate::{
    THEME,
    helpers::spawn,
    router::helpers::persist_nav_order,
    session::phase::{SESSION, SessionPhase},
    storage::background_errors::report_nonfatal,
};
use dioxus::prelude::*;

/// Persists the current theme — guest store for anonymous, `AppState` for authenticated.
fn persist_theme(theme: &str) {
    if matches!(*SESSION.peek(), SessionPhase::Anonymous) {
        let theme = theme.to_string();
        spawn(async move {
            if let Err(e) = crate::user::store_guest_theme(&theme).await {
                report_nonfatal("theme", "Failed to persist guest theme", e);
            }
        });
    } else {
        persist_nav_order();
    }
}

/// Theme dropdown with three options: System, Light, Dark.
///
/// When `compact` is true, the trigger shows only the icon (for tight spaces like the activity bar).
/// When false, it shows both icon and label (for settings pages).
#[component]
pub fn ThemeDropdown(#[props(default = false)] compact: bool) -> Element {
    let current_theme = THEME.read();
    let (theme_icon, theme_label) = match current_theme.as_str() {
        "light" => ("icon-[line-md--sunny-twotone] text-warning", "Light"),
        "dark" => ("icon-[line-md--moon-twotone] text-secondary", "Dark"),
        _ => (
            "icon-[line-md--laptop-twotone] text-base-content/60",
            "System",
        ),
    };

    let trigger_class = if compact {
        "flex items-center bg-base-200/80 backdrop-blur-sm rounded-full p-1.5 shadow-sm cursor-pointer border border-base-300"
    } else {
        "btn btn-sm btn-ghost gap-2"
    };

    rsx! {
        div { class: "dropdown dropdown-end",
            div {
                tabindex: "0",
                role: "button",
                class: trigger_class,
                "aria-label": "Theme",
                span { class: "{theme_icon}" }
                if !compact {
                    {theme_label}
                }
            }
            ul {
                tabindex: "0",
                class: "dropdown-content bg-base-300 rounded-box z-1 mt-2 w-36 p-2 shadow-2xl",
                li {
                    button {
                        class: "btn btn-sm btn-ghost w-full justify-start gap-2",
                        class: if *current_theme == "system" { "btn-active" },
                        onclick: move |_| {
                            "system".clone_into(&mut THEME.write());
                            persist_theme("system");
                        },
                        span { class: "icon-[line-md--laptop-twotone]" }
                        "System"
                    }
                }
                li {
                    button {
                        class: "btn btn-sm btn-ghost w-full justify-start gap-2",
                        class: if *current_theme == "light" { "btn-active" },
                        onclick: move |_| {
                            "light".clone_into(&mut THEME.write());
                            persist_theme("light");
                        },
                        span { class: "icon-[line-md--sunny-twotone]" }
                        "Light"
                    }
                }
                li {
                    button {
                        class: "btn btn-sm btn-ghost w-full justify-start gap-2",
                        class: if *current_theme == "dark" { "btn-active" },
                        onclick: move |_| {
                            "dark".clone_into(&mut THEME.write());
                            persist_theme("dark");
                        },
                        span { class: "icon-[line-md--moon-twotone]" }
                        "Dark"
                    }
                }
            }
        }
    }
}
