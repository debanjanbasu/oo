use dioxus::prelude::*;

#[component]
pub fn Chat() -> Element {
    rsx! {
        div { class: "grid min-h-dvh place-items-center p-4",
            div { class: "prose text-center",
                h2 { "Chat" }
                p { "Coming soon..." }
            }
        }
    }
}
