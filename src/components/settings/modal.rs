//! Small helper for opening HTML dialogs by id.

use dioxus::prelude::*;

#[derive(Clone, Copy)]
pub struct ModalController {
    pub open_click: EventHandler<MouseEvent>,
    pub close_now: Callback<()>,
}

/// Calls a method (`showModal` / `close`) on a `<dialog>` element.
///
/// On WASM targets we use `web_sys` for direct DOM access.
/// On native (desktop/mobile) we use `dioxus::document::eval` which
/// executes JS inside the webview.
#[cfg(target_arch = "wasm32")]
fn call_dialog_method(id: &str, method: &str, failure_message: &'static str) {
    use crate::storage::background_errors::report_nonfatal;
    use js_sys::{Function, Reflect};
    use wasm_bindgen::JsCast;

    if let Some(window) = web_sys::window()
        && let Some(document) = window.document()
        && let Some(el) = document.get_element_by_id(id)
        && let Ok(dialog_method) =
            Reflect::get(&el, &method.into()).and_then(|f| f.dyn_into::<Function>())
        && let Err(e) = dialog_method.call0(&el)
    {
        report_nonfatal("settings.modal", failure_message, format!("{e:?}"));
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn call_dialog_method(id: &str, method: &str, _failure_message: &'static str) {
    let js = format!("document.getElementById('{id}')?.{method}()");
    dioxus::document::eval(&js);
}

/// Returns callbacks for opening and closing a dialog by id.
pub fn use_modal_controller(id: &'static str) -> ModalController {
    let open_click = Callback::new(move |_| {
        call_dialog_method(id, "showModal", "Failed to open settings modal");
    });

    let close_now = Callback::new(move |()| {
        call_dialog_method(id, "close", "Failed to close settings modal");
    });

    ModalController {
        open_click,
        close_now,
    }
}
