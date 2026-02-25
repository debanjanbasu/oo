//! PIN change sub-component for the security settings page.

use crate::{helpers::post_register::validate_pin, models::user, USER};
use dioxus::prelude::*;

#[derive(Default)]
struct PinDraft {
    cur: String,
    next: String,
    confirm: String,
    saved: bool,
}

#[component]
pub(super) fn PinChange(
    username: String,
    mut stored_pin: Signal<String>,
    bio_enabled: Signal<bool>,
) -> Element {
    let mut draft = use_signal(PinDraft::default);

    rsx! {
        ul { class: "list bg-base-100 rounded-box shadow-md",
            li { class: "p-4 pb-0 text-xs opacity-60 tracking-wide", "Device PIN" }
            li { class: "list-row",
                fieldset { class: "fieldset list-col-grow gap-2",
                    {
                        let d = draft.read();
                        let cur_incorrect = d.cur.len() >= 6 && d.cur != *stored_pin.read();
                        rsx! {
                            div { class: "w-full",
                                label {
                                    class: "input validator w-full",
                                    class: if cur_incorrect { "validator-error" },
                                    input {
                                        r#type: "password",
                                        inputmode: "numeric",
                                        placeholder: "Current PIN",
                                        required: true,
                                        pattern: "[0-9]{{6,}}",
                                        value: d.cur.clone(),
                                        oninput: move |ev| {
                                            let mut d = draft.write();
                                            d.cur = ev.value();
                                            d.saved = false;
                                        }
                                    }
                                }
                                p { class: "validator-hint",
                                    if cur_incorrect {
                                        "Incorrect current PIN"
                                    } else {
                                        "6 or more digits"
                                    }
                                }
                            }
                        }
                    }
                    div { class: "w-full",
                        label { class: "input validator w-full",
                            input {
                                r#type: "password",
                                inputmode: "numeric",
                                placeholder: "New PIN",
                                required: true,
                                pattern: "[0-9]{{6,}}",
                                value: draft.read().next.clone(),
                                oninput: move |ev| draft.write().next = ev.value()
                            }
                        }
                        p { class: "validator-hint", "6 or more digits" }
                    }
                    {
                        let d = draft.read();
                        let mismatch = !d.confirm.is_empty() && d.confirm != d.next;
                        rsx! {
                            div { class: "w-full",
                                label {
                                    class: "input validator w-full",
                                    class: if mismatch { "validator-error" },
                                    input {
                                        r#type: "password",
                                        inputmode: "numeric",
                                        placeholder: "Confirm PIN",
                                        required: true,
                                        pattern: "[0-9]{{6,}}",
                                        value: d.confirm.clone(),
                                        oninput: {
                                            move |ev| {
                                                draft.write().confirm = ev.value();
                                                let val = ev.value();
                                                let name = username.clone();
                                                async move {
                                                    let (cur, next) = {
                                                        let d = draft.read();
                                                        (d.cur.clone(), d.next.clone())
                                                    };
                                                    let bio = bio_enabled();
                                                    if cur == *stored_pin.read() && validate_pin(&next) && val == next {
                                                        user::update_security(&name, &val, bio).await?;
                                                            USER.with_mut(|u| {
                                                                if let Some(u) = u.as_mut() {
                                                                    u.set_pin(&val);
                                                                }
                                                            });
                                                            stored_pin.set(val);
                                                            let mut d = draft.write();
                                                            d.cur.clear();
                                                            d.next.clear();
                                                            d.confirm.clear();
                                                            d.saved = true;
                                                        }
                                                    Ok(())
                                                }
                                            }
                                        }
                                    }
                                }
                                p { class: "validator-hint",
                                    if mismatch {
                                        "PINs do not match"
                                    } else {
                                        "6 or more digits"
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if draft.read().saved {
                li { class: "p-4 text-success text-xs text-center", "PIN updated ✓" }
            }
        }
    }
}
