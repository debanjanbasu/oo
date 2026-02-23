//! Global error toast rendered by the root `ErrorBoundary`.

use dioxus::prelude::*;

/// Displays a dismissible error alert that slides in from the top.
#[component]
pub fn ErrorToast(error: ErrorContext) -> Element {
    rsx! {
        // Top-center on mobile, top-right on sm+; slides down with a motion preset animation.
        div {
            class: "toast toast-top toast-center sm:toast-end z-100 max-w-md p-4 motion-preset-slide-down motion-duration-500",
            role: "alert",
            "aria-live": "assertive",
            div { class: "alert alert-error alert-horizontal shadow-lg",
                span { class: "icon-[line-md--alert-circle-twotone-loop] text-2xl", "aria-hidden": "true" }
                div {
                    h3 { class: "font-bold text-sm", "Application Error" }
                    div { class: "text-xs opacity-90 wrap-break-word",
                        if let Some(err) = error.error() {
                            "{err}"
                        }
                    }
                }
                button {
                    class: "btn btn-ghost btn-xs btn-circle",
                    "aria-label": "Dismiss error",
                    onclick: move |_| error.clear_errors(),
                    span { class: "icon-[line-md--close-square-twotone] text-sm", "aria-hidden": "true" }
                }
            }
        }
    }
}
