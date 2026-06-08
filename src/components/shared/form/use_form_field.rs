use std::rc::Rc;

use dioxus::prelude::*;

#[derive(Clone)]
pub struct FormFieldHandle {
    pub value: Signal<String>,
    pub error: Memo<Option<&'static str>>,
    pub is_valid: Memo<bool>,
    pub is_dirty: Signal<bool>,
}

pub fn use_form_field_manual(
    initial: &str,
    validator: impl Fn(&str) -> Option<&'static str> + 'static,
) -> FormFieldHandle {
    let value = use_signal(|| initial.to_owned());
    let is_dirty = use_signal(|| false);
    let validator = Rc::new(validator);

    let error = {
        let validator = Rc::clone(&validator);
        use_memo(move || {
            let v = value.read();
            if !is_dirty() || v.is_empty() {
                return None;
            }
            validator(&v)
        })
    };

    let is_valid = use_memo(move || {
        let v = value.read();
        !v.is_empty() && is_dirty() && validator(&v).is_none()
    });

    FormFieldHandle {
        value,
        error,
        is_valid,
        is_dirty,
    }
}