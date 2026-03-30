//! Global error toast rendered by the root `ErrorBoundary`.

use dioxus::prelude::*;

/// Displays a dismissible error alert that slides in from the top.
#[component]
pub fn ErrorToast(error: ErrorContext) -> Element {
    rsx! {
        // Top-center on mobile, top-right on sm+; slides down with a motion preset animation.
        div {
            class: "toast toast-top toast-center sm:toast-end z-1100 max-w-md p-4",
            role: "alert",
            "aria-live": "assertive",
            div { class: "alert alert-error alert-horizontal shadow-lg",
                span {
                    class: "icon-[line-md--alert-circle-twotone-loop]",
                    "aria-hidden": "true",
                }
                div {
                    h3 { class: "font-bold", "Application Error" }
                    div { class: "wrap-break-word",
                        if let Some(err) = error.error() {
                            "{err}"
                        }
                    }
                }
                button {
                    class: "btn btn-ghost btn-sm btn-circle",
                    "aria-label": "Dismiss error",
                    onclick: move |_| error.clear_errors(),
                    span {
                        class: "icon-[line-md--close-square-twotone]",
                        "aria-hidden": "true",
                    }
                }
            }
        }
    }
}
