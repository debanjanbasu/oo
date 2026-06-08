use dioxus::prelude::*;

use super::use_form_field::FormFieldHandle;

fn shared_oninput(value: Signal<String>, is_dirty: Signal<bool>) -> impl FnMut(FormEvent) + 'static {
    let mut value = value;
    let mut is_dirty = is_dirty;
    move |evt: FormEvent| {
        value.set(evt.value());
        is_dirty.set(true);
    }
}

fn shared_hint(handle: &FormFieldHandle, hint: Option<&str>) -> Element {
    rsx! {
        p { class: "validator-hint",
            if let Some(err) = (handle.error)() {
                {err}
            } else if let Some(h) = hint {
                {h}
            }
        }
    }
}

pub fn render_validated_password(
    handle: &FormFieldHandle,
    label: &str,
    hint: Option<&str>,
    placeholder: Option<&str>,
    autocomplete: Option<&str>,
) -> Element {
    let oninput = shared_oninput(handle.value, handle.is_dirty);
    let has_error = (handle.error)().is_some();

    rsx! {
        div { class: "w-full",
            label {
                class: "input input-sm validator w-full",
                class: if has_error { "validator-error" },
                span { class: "label-text opacity-60", "{label}" }
                input {
                    r#type: "password",
                    value: "{handle.value}",
                    required: true,
                    oninput,
                    placeholder: placeholder.unwrap_or_default(),
                    autocomplete: autocomplete.unwrap_or("off"),
                }
            }
            {shared_hint(handle, hint)}
        }
    }
}

pub fn render_validated_pin(
    handle: &FormFieldHandle,
    label: &str,
    hint: Option<&str>,
    minlength: usize,
) -> Element {
    let oninput = shared_oninput(handle.value, handle.is_dirty);
    let has_error = (handle.error)().is_some();
    let min = format!("{minlength}");

    rsx! {
        div { class: "w-full",
            label {
                class: "input input-sm validator w-full",
                class: if has_error { "validator-error" },
                span { class: "label-text opacity-60", "{label}" }
                input {
                    r#type: "password",
                    inputmode: "numeric",
                    value: "{handle.value}",
                    required: true,
                    pattern: format!("[0-9]{{{minlength},}}"),
                    minlength: min,
                    oninput,
                }
            }
            {shared_hint(handle, hint)}
        }
    }
}

pub fn render_validated_date(
    handle: &FormFieldHandle,
    label: &str,
    hint: Option<&str>,
) -> Element {
    let oninput = shared_oninput(handle.value, handle.is_dirty);
    let has_error = (handle.error)().is_some();

    rsx! {
        div { class: "w-full",
            label {
                class: "input input-sm validator w-full",
                class: if has_error { "validator-error" },
                span { class: "label-text opacity-60", "{label}" }
                input {
                    r#type: "date",
                    value: "{handle.value}",
                    required: true,
                    oninput,
                }
            }
            {shared_hint(handle, hint)}
        }
    }
}