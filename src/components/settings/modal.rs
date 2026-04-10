//! Small helper for opening HTML dialogs by id.

use dioxus::prelude::*;

#[cfg(target_arch = "wasm32")]
use crate::helpers::sync::background_errors::report_nonfatal;

#[cfg(target_arch = "wasm32")]
use js_sys::{Function, Reflect};

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsCast;

#[derive(Clone, Copy)]
pub struct ModalController {
    pub open_click: EventHandler<MouseEvent>,
    pub close_now: Callback<()>,
}

#[cfg(target_arch = "wasm32")]
fn call_dialog_method(id: &str, method: &str, failure_message: &'static str) {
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

/// Returns callbacks for opening and closing a dialog by id.
pub fn use_modal_controller(id: &'static str) -> ModalController {
    let open_click = Callback::new(move |_| {
        #[cfg(target_arch = "wasm32")]
        call_dialog_method(id, "showModal", "Failed to open settings modal");

        #[cfg(not(target_arch = "wasm32"))]
        let _ = id;
    });

    let close_now = Callback::new(move |()| {
        #[cfg(target_arch = "wasm32")]
        call_dialog_method(id, "close", "Failed to close settings modal");

        #[cfg(not(target_arch = "wasm32"))]
        let _ = id;
    });

    ModalController {
        open_click,
        close_now,
    }
}
