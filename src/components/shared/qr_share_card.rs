//! Shared QR display card with download and share actions.

use std::sync::Arc;

use base64::engine::{Engine, general_purpose::STANDARD};
use bytes::Bytes;
use dioxus::prelude::*;

use crate::platform::share;

#[component]
pub fn QrShareCard(
    title: &'static str,
    description: &'static str,
    webp: Bytes,
    link: String,
    download_filename: &'static str,
    details: Element,
    #[props(default = true)] show_actions: bool,
    #[props(default)] share_message: Option<String>,
    #[props(default)] copy_text: Option<String>,
    #[props(default)] share_text: Option<String>,
) -> Element {
    let download_webp = webp.clone();
    let share_webp = webp.clone();
    let data_url = format!("data:image/webp;base64,{}", STANDARD.encode(&webp));
    let effective_copy: Arc<str> = Arc::from(
        copy_text
            .as_deref()
            .or(share_message.as_deref())
            .unwrap_or(link.as_str()),
    );
    let effective_share_text: Arc<str> = Arc::from(
        share_text
            .as_deref()
            .or(share_message.as_deref())
            .unwrap_or(link.as_str()),
    );

    rsx! {
        div { class: "card bg-base-200 shadow-sm",
            div { class: "card-body p-4 gap-3",
                h3 { "{title.to_string()}" }
                p { class: "text-base-content/60", "{description.to_string()}" }

                if cfg!(target_arch = "wasm32") {
                    button {
                        class: "w-full max-w-40 mx-auto block rounded-box focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-secondary",
                        r#type: "button",
                        title: "Download QR image",
                        "aria-label": "Download QR image",
                        onclick: move |_| share::download_bytes(&download_webp, download_filename, "image/webp"),
                        img {
                            class: "w-full h-auto",
                            src: "{data_url.to_string()}",
                            alt: "QR code",
                        }
                    }
                } else {
                    div { class: "w-full max-w-40 mx-auto",
                        img {
                            class: "w-full h-auto",
                            src: "{data_url.to_string()}",
                            alt: "QR code",
                        }
                    }
                }

                {details}

                if show_actions {
                    div { class: "flex justify-center gap-2",
                        button {
                            class: "btn btn-sm btn-ghost",
                            "aria-label": "Copy identity to clipboard",
                            onclick: move |_| {
                                let text = Arc::clone(&effective_copy);
                                async move {
                                    share::copy_to_clipboard(&text).await;
                                }
                            },
                            span { class: "icon-[heroicons--clipboard-document]" }
                            "Copy"
                        }
                        button {
                            class: "btn btn-sm btn-secondary",
                            "aria-label": "Share invite link via another app",
                            onclick: move |_| {
                                let text = Arc::clone(&effective_share_text);
                                let webp = share_webp.clone();
                                async move {
                                    share::share_text_and_image(&text, &webp).await;
                                }
                            },
                            span { class: "icon-[heroicons--share]" }
                            "Share"
                        }
                    }
                }
            }
        }
    }
}
