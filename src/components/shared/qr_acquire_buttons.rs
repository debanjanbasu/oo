//! Shared QR acquisition controls (camera scan + image upload).

use dioxus::prelude::*;

use crate::helpers::{qr_scanner, spawn};

use super::QrScannerOverlay;

/// Renders join-compatible buttons for camera scan and image upload,
/// and manages a fullscreen scanner overlay for camera-based QR capture.
#[component]
pub fn QrAcquireButtons(
    on_result: EventHandler<String>,
    #[props(default = "Scan QR code")] scan_aria_label: &'static str,
    #[props(default = "Upload QR image")] upload_aria_label: &'static str,
) -> Element {
    let mut show_scanner = use_signal(|| false);
    let can_scan = qr_scanner::can_scan();
    let can_upload = qr_scanner::can_decode_image_file();

    if !can_scan && !can_upload {
        return rsx! {};
    }

    let on_result_upload = on_result.clone();
    let on_result_scan = on_result;

    rsx! {
        if can_scan {
            button {
                class: "btn btn-secondary btn-sm btn-square join-item",
                "aria-label": "{scan_aria_label}",
                onclick: move |_| show_scanner.set(true),
                span {
                    class: "icon-[heroicons--qr-code]",
                    "aria-hidden": "true",
                }
            }
        }

        if can_upload {
            button {
                class: "btn btn-secondary btn-sm btn-square join-item",
                "aria-label": "{upload_aria_label}",
                onclick: move |_| {
                    spawn(async move {
                        let result = qr_scanner::scan_image_file_async().await;
                        if !result.is_empty() {
                            on_result_upload.call(result);
                        }
                    });
                },
                span {
                    class: "icon-[line-md--image-twotone]",
                    "aria-hidden": "true",
                }
            }
        }

        if show_scanner() {
            QrScannerOverlay {
                on_result: move |result: String| {
                    show_scanner.set(false);
                    if !result.is_empty() {
                        on_result_scan.call(result);
                    }
                }
            }
        }
    }
}
