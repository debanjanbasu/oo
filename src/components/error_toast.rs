use dioxus::prelude::*;

#[component]
pub fn ErrorToast(error: ErrorContext) -> Element {
    rsx! {
        div { class: "toast toast-top toast-center sm:toast-end z-100 max-w-md p-4 motion-preset-slide-down motion-duration-500",
            div { class: "alert alert-error shadow-lg flex flex-row items-center gap-4 border-2 border-white/20",
                span { class: "icon-[line-md--alert-circle-twotone-loop] text-2xl shrink-0" }
                div { class: "grow overflow-hidden",
                    h3 { class: "font-bold text-sm", "Application Error" }
                    div { class: "text-xs opacity-90 wrap-break-word",
                        if let Some(err) = error.error() {
                            "{err}"
                        }
                    }
                }
                button {
                    class: "btn btn-ghost btn-xs btn-circle",
                    onclick: move |_| error.clear_errors(),
                    span { class: "icon-[line-md--close-square-twotone] text-sm" }
                }
            }
        }
    }
}
