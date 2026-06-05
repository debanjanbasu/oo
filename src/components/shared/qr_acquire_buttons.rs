//! Shared QR acquisition controls (camera scan + image upload).

use dioxus::prelude::*;

use crate::helpers::spawn;
use crate::platform::qr_scanner;

use super::QrScannerOverlay;

/// Renders join-compatible buttons for camera scan and image upload,
/// and manages a fullscreen scanner overlay for camera-based QR capture.
#[component]
pub fn QrAcquireButtons(
    on_result: EventHandler<String>,
    on_error: Option<EventHandler<String>>,
    #[props(default = "Scan QR code")] scan_aria_label: &'static str,
    #[props(default = "Upload QR image")] upload_aria_label: &'static str,
) -> Element {
    let mut show_scanner = use_signal(|| false);
    let can_scan = qr_scanner::can_scan();

    let on_result_scan = on_result;

    // File upload via <input type="file"> works on web and desktop webviews but
    // not on mobile (iOS/Android) where the Dioxus file bridge cannot deliver bytes.
    let show_upload = cfg!(target_arch = "wasm32")
        || cfg!(target_os = "macos")
        || cfg!(target_os = "linux")
        || cfg!(target_os = "windows");

    rsx! {
        if can_scan {
            button {
                class: "btn btn-sm btn-secondary btn-square join-item",
                "aria-label": "{scan_aria_label.to_string()}",
                onclick: move |_| show_scanner.set(true),
                span {
                    class: "icon-[heroicons--qr-code]",
                    "aria-hidden": "true",
                }
            }
        }

        if show_upload {
            label {
                class: "btn btn-sm btn-secondary btn-square join-item",
                "aria-label": "{upload_aria_label.to_string()}",
                input {
                    r#type: "file",
                    accept: "image/png,image/jpeg,image/webp,image/gif,image/avif",
                    class: "hidden",
                    onchange: move |e: Event<FormData>| {
                        let files = e.files();
                        spawn(async move {
                            let Some(first) = files.first() else {
                                return;
                            };
                            let Ok(bytes) = first.read_bytes().await else {
                                if let Some(handler) = &on_error {
                                    handler.call("Failed to read the uploaded image".to_string());
                                }
                                return;
                            };
                            if let Some(content) = qr_scanner::decode_image_bytes(&bytes) {
                                on_result.call(content);
                            } else if let Some(handler) = &on_error {
                                handler.call("No QR code found in the uploaded image".to_string());
                            }
                        });
                    },
                }
                span {
                    class: "icon-[line-md--image-twotone]",
                    "aria-hidden": "true",
                }
            }
        }

        if show_scanner() {
            QrScannerOverlay {
                on_result: move |result: Option<String>| {
                    show_scanner.set(false);
                    if let Some(content) = result {
                        on_result_scan.call(content);
                    }
                }
            }
        }
    }
}
