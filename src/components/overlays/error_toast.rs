//! Global error toast rendered by the root `ErrorBoundary`.

use dioxus::prelude::*;

use crate::helpers::async_utils::sleep_ms;

/// Auto-dismiss delay for non-actionable errors.
const AUTO_DISMISS_MS: u64 = 8_000;

/// Displays a dismissible error alert that slides in from the top.
/// Non-actionable errors auto-dismiss after 8 seconds.
#[component]
pub fn ErrorToast(error: ErrorContext) -> Element {
    let error_for_text = error.clone();
    let error_text = use_memo(move || error_for_text.error().map(|err| err.to_string()));

    // Auto-dismiss only when the underlying error content changes.
    use_effect({
        let auto_dismiss = error.clone();
        move || {
            if error_text().is_none() {
                return;
            }
            let ctx = auto_dismiss.clone();
            spawn(async move {
                sleep_ms(AUTO_DISMISS_MS).await;
                ctx.clear_errors();
            });
        }
    });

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
                    h3 { "Application Error" }
                    div { class: "wrap-break-word",
                        if let Some(err) = error_text() {
                            "{err.to_string()}"
                        }
                    }
                }
                button {
                    class: "btn btn-sm btn-ghost btn-circle",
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
