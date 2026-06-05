//! Shared modal dialog shell with native `<dialog>` semantics.

use std::sync::atomic::{AtomicU64, Ordering};

use dioxus::{document, prelude::*};

use crate::platform::share_urls::json_string;

static NEXT_MODAL_DIALOG_ID: AtomicU64 = AtomicU64::new(1);
const RETURN_FOCUS_STORE_KEY: &str = "__ooModalReturnFocus";

#[must_use]
pub fn use_modal_dialog_id(prefix: &'static str) -> String {
    use_hook(move || {
        format!(
            "{prefix}-{}",
            NEXT_MODAL_DIALOG_ID.fetch_add(1, Ordering::Relaxed)
        )
    })
}

fn eval_modal_script(script: &str) {
    let _ = document::eval(script);
}

fn open_modal_dialog(dialog_id: &str) {
    let dialog_id = json_string(dialog_id);
    let script = format!(
        r#"(() => {{
  const dialog = document.getElementById({dialog_id});
  if (!(dialog instanceof HTMLDialogElement)) {{
    return;
  }}
  window.{RETURN_FOCUS_STORE_KEY} ??= new Map();
  if (!window.{RETURN_FOCUS_STORE_KEY}.has(dialog.id)) {{
    window.{RETURN_FOCUS_STORE_KEY}.set(
      dialog.id,
      document.activeElement instanceof HTMLElement ? document.activeElement : null,
    );
  }}
  try {{
    if (dialog.open) {{
      dialog.close();
    }}
    dialog.showModal();
  }} catch (_) {{
    dialog.setAttribute("open", "");
  }}
}})();"#
    );
    eval_modal_script(&script);
}

pub fn close_modal_dialog(dialog_id: &str) {
    let dialog_id = json_string(dialog_id);
    let script = format!(
        r#"(() => {{
  const dialogId = {dialog_id};
  const store = window.{RETURN_FOCUS_STORE_KEY};
  const previous = store instanceof Map ? store.get(dialogId) : null;
  const dialog = document.getElementById(dialogId);
  if (dialog instanceof HTMLDialogElement) {{
    try {{
      if (dialog.open) {{
        dialog.close();
      }}
    }} catch (_) {{
      dialog.removeAttribute("open");
    }}
  }}
  if (previous instanceof HTMLElement) {{
    previous.focus();
  }}
  if (store instanceof Map) {{
    store.delete(dialogId);
  }}
}})();"#
    );
    eval_modal_script(&script);
}

#[component]
pub fn ModalDialog(
    dialog_id: String,
    title: &'static str,
    on_close: EventHandler<()>,
    #[props(default = "")] panel_class: &'static str,
    #[props(default = "")] title_class: &'static str,
    #[props(default = false)] show_close_button: bool,
    #[props(default = false)] close_button_autofocus: bool,
    #[props(default = "Close dialog")] close_button_label: &'static str,
    #[props(default = false)] close_disabled: bool,
    children: Element,
) -> Element {
    let dialog_id_for_mount = dialog_id.clone();
    use_future(move || {
        let dialog_id = dialog_id_for_mount.clone();
        async move {
            open_modal_dialog(&dialog_id);
        }
    });

    let title_id = format!("{dialog_id}-title");
    let dialog_id_for_cancel = dialog_id.clone();
    let dialog_id_for_backdrop = dialog_id.clone();
    let dialog_id_for_button = dialog_id.clone();

    rsx! {
        dialog {
            id: "{dialog_id.to_string()}",
            class: "modal",
            open: true,
            role: "dialog",
            "aria-modal": "true",
            "aria-labelledby": "{title_id.to_string()}",
            oncancel: move |event| {
                event.prevent_default();
                if close_disabled {
                    return;
                }
                close_modal_dialog(&dialog_id_for_cancel);
                on_close.call(());
            },
            onclick: move |_| {
                if close_disabled {
                    return;
                }
                close_modal_dialog(&dialog_id_for_backdrop);
                on_close.call(());
            },

            div {
                class: "modal-box {panel_class}",
                onclick: move |event| event.stop_propagation(),

                div { class: "mb-4 flex items-start justify-between gap-3",
                    h2 {
                        id: "{title_id.to_string()}",
                        class: "flex-1 {title_class}",
                        "{title.to_string()}"
                    }
                    if show_close_button {
                        button {
                            r#type: "button",
                            class: "btn btn-sm btn-circle btn-ghost",
                            disabled: close_disabled,
                            autofocus: close_button_autofocus,
                            "aria-label": close_button_label,
                            onclick: move |_| {
                                if close_disabled {
                                    return;
                                }
                                close_modal_dialog(&dialog_id_for_button);
                                on_close.call(());
                            },
                            "\u{2715}"
                        }
                    }
                }

                {children}
            }
        }
    }
}
