//! Small helper for opening HTML dialogs by id.

use dioxus::prelude::*;

#[cfg(target_arch = "wasm32")]
use crate::helpers::sync::background_errors::report_nonfatal;

#[cfg(target_arch = "wasm32")]
use js_sys::{Function, Reflect};

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsCast;

/// Returns a callback that opens a dialog (`showModal`) for the given element id.
pub fn use_modal_opener(id: &'static str) -> EventHandler<MouseEvent> {
    Callback::new(move |_| {
        #[cfg(target_arch = "wasm32")]
        if let Some(window) = web_sys::window()
            && let Some(document) = window.document()
            && let Some(el) = document.get_element_by_id(id)
            && let Ok(dialog) = Reflect::get(&el, &"showModal".into())
                .and_then(|f| f.dyn_into::<Function>())
            && let Err(e) = dialog.call0(&el)
        {
            report_nonfatal("settings.modal", "Failed to open settings modal", format!("{e:?}"));
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let _id = id;
        }
    })
}
