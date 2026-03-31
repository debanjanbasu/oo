//! Shared QR display card with download and share actions.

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
) -> Element {
    let download_png = png;
    let share_svg = svg.clone();
    let share_link = link;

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
                                let share_svg = share_svg.clone();
                                async move { share::share_image_svg(&share_svg, image_filename).await; }
                            },
                            span { class: "icon-[heroicons--photo]" }
                            "Image"
                        }
                        button {
                            class: "btn btn-sm btn-ghost",
                            "aria-label": "Share QR link",
                            onclick: move |_| {
                                let share_link = share_link.clone();
                                async move { share::share_text(&share_link).await; }
                            },
                            span { class: "icon-[heroicons--link]" }
                            "Link"
                        }
                    }
                }
            }
        }
    }
}
