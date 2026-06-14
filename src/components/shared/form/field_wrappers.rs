use dioxus::prelude::*;

use super::use_form_field::FormFieldHandle;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum HintVisibility {
    Always,
    ErrorOnly,
}

fn shared_oninput(value: Signal<String>, is_dirty: Signal<bool>) -> impl FnMut(FormEvent) + 'static {
    let mut value = value;
    let mut is_dirty = is_dirty;
    move |evt: FormEvent| {
        value.set(evt.value());
        is_dirty.set(true);
    }
}

const fn hint_text<'a>(
    error: Option<&'a str>,
    hint: Option<&'a str>,
    visibility: HintVisibility,
) -> Option<&'a str> {
    match error {
        Some(err) => Some(err),
        None => match visibility {
            HintVisibility::Always => hint,
            HintVisibility::ErrorOnly => None,
        },
    }
}

fn shared_hint(handle: &FormFieldHandle, hint: Option<&str>, visibility: HintVisibility) -> Element {
    hint_text((handle.error)(), hint, visibility).map_or_else(
        || rsx! {},
        |text| rsx! {
            p { class: "validator-hint", "{text}" }
        },
    )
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
            input {
                class: "input input-sm validator w-full",
                class: if has_error { "validator-error" },
                r#type: "password",
                value: "{handle.value}",
                required: true,
                oninput,
                "aria-label": label,
                placeholder: placeholder.unwrap_or(label),
                autocomplete: autocomplete.unwrap_or("off"),
            }
            {shared_hint(handle, hint, HintVisibility::ErrorOnly)}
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
            input {
                class: "input input-sm validator w-full",
                class: if has_error { "validator-error" },
                r#type: "password",
                inputmode: "numeric",
                value: "{handle.value}",
                required: true,
                pattern: format!("[0-9]{{{minlength},}}"),
                minlength: min,
                oninput,
                "aria-label": label,
                placeholder: label,
            }
            {shared_hint(handle, hint, HintVisibility::ErrorOnly)}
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
            {shared_hint(handle, hint, HintVisibility::Always)}
        }
    }
}
