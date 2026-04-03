//! Shared QR display card with download and share actions.

use std::sync::Arc;

use bytes::Bytes;
use dioxus::prelude::*;

use crate::helpers::share;

#[component]
pub fn QrShareCard(
    title: &'static str,
    description: &'static str,
    svg: String,
    png: Bytes,
    link: String,
    image_filename: &'static str,
    download_filename: &'static str,
    details: Element,
    #[props(default = true)] show_actions: bool,
    #[props(default)] share_message: Option<String>,
    #[props(default)] copy_text: Option<String>,
    #[props(default)] share_text: Option<String>,
    #[props(default)] share_title: Option<String>,
) -> Element {
    let download_png = png;
    let share_svg: Arc<str> = Arc::from(svg.as_str());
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
    let effective_share_title: Arc<str> = Arc::from(share_title.as_deref().unwrap_or(title));
    let share_svg_image = Arc::clone(&share_svg);
    let share_svg_share = Arc::clone(&share_svg);

    rsx! {
        div { class: "card bg-base-200 shadow-sm",
            div { class: "card-body p-4 gap-3",
                h3 { class: "text-sm font-semibold", "{title}" }
                p { class: "text-base-content/60", "{description}" }

                div {
                    class: "w-full max-w-40 mx-auto cursor-pointer",
                    "aria-label": "Download QR image",
                    onclick: move |_| share::download_bytes(&download_png, download_filename, "image/png"),
                    div {
                        class: "[&>svg]:w-full [&>svg]:h-auto",
                        dangerous_inner_html: "{svg}",
                    }
                }

                {details}

                if show_actions {
                    div { class: "flex justify-center gap-2",
                        button {
                            class: "btn btn-sm btn-ghost",
                            "aria-label": "Share QR image",
                            onclick: move |_| {
                                let svg = Arc::clone(&share_svg_image);
                                async move { share::share_image_svg(&svg, image_filename).await; }
                            },
                            span { class: "icon-[heroicons--photo]" }
                            "Image"
                        }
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
                                let svg = Arc::clone(&share_svg_share);
                                let text = Arc::clone(&effective_share_text);
                                let title = Arc::clone(&effective_share_title);
                                async move {
                                    let _ =
                                        share::share_image_with_text(&svg, image_filename, &text, &title)
                                            .await;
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
