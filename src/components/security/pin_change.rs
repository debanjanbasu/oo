//! PIN change sub-component for the security settings page.

use crate::{helpers::post_register::validate_pin, models::user, USER};
use dioxus::prelude::*;

#[derive(Default)]
struct PinDraft {
    cur: String,
    next: String,
    confirm: String,
    saved: bool,
    cur_invalid: bool,
}

#[component]
pub(super) fn PinChange(username: String, bio_enabled: Signal<bool>) -> Element {
    let mut draft = use_signal(PinDraft::default);
    let mismatch = use_memo(move || {
        let d = draft.read();
        !d.confirm.is_empty() && d.confirm != d.next
    });

    rsx! {
                    ul { class: "list bg-base-100 rounded-box shadow-md",
                        li { class: "p-4 pb-0 tracking-wide", "Device PIN" }
                        li { class: "list-row",
                            fieldset { class: "fieldset list-col-grow gap-2",
                                {
                                    let d = draft.read();
                                    rsx! {
                                        div { class: "w-full",
                                            label {
                                                class: "input input-sm validator w-full",
                                                class: if d.cur_invalid { "validator-error" },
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
                                                        d.cur_invalid = false;
                                                    }
                                                }
                                            }
                                            p { class: "validator-hint",
                                                if d.cur_invalid {
                                                    "Incorrect current PIN"
                                                } else {
                                                    "6 or more digits"
                                                }
                                            }
                                        }
                                    }
                                }
                                div { class: "w-full",
                                    label { class: "input input-sm validator w-full",
                                        input {
                                            r#type: "password",
                                            inputmode: "numeric",
                                            placeholder: "New PIN",
                                            required: true,
                                            pattern: "[0-9]{{6,}}",
                                            value: draft.read().next.clone(),
                                            oninput: move |ev| {
                                                let mut d = draft.write();
                                                d.next = ev.value();
                                                d.saved = false;
                                            }
                                        }
                                    }
                                    p { class: "validator-hint", "6 or more digits" }
                                }
            {
            rsx! {
    div { class: "w-full",
    label {
    class: "input input-sm validator w-full",
    class: if mismatch() { "validator-error" },
    input {
    r#type: "password",
    inputmode: "numeric",
    placeholder: "Confirm PIN",
    required: true,
    pattern: "[0-9]{{6,}}",
    value: draft.read().confirm.clone(),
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
                                                                if !validate_pin(&cur) || !validate_pin(&next) || val != next {
                                                                    return Ok(());
                                                                }
                                                                if !user::verify_pin(&name, &cur).await? {
                                                                    draft.write().cur_invalid = true;
                                                                    return Ok(());
                                                                }
                                                                let updated = user::update_security(&name, &val, bio).await?;
                                                                USER.with_mut(|u| {
                                                                    if let Some(current) = u.as_mut() {
                                                                        current.set_pin_hash(updated.pin_hash());
                                                                        current.set_biometrics_enabled(updated.biometrics_enabled());
                                                                    }
                                                                });
                                                                let mut d = draft.write();
                                                                d.cur.clear();
                                                                d.next.clear();
                                                                d.confirm.clear();
                                                                d.saved = true;
                                                                d.cur_invalid = false;
                                                                Ok(())
                                                            }
                                                        }
                                                    }
                                                }
                                            }
        p { class: "validator-hint",
        if mismatch() {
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
                            li { class: "p-4 text-success text-center", "PIN updated ✓" }
                        }
                    }
                }
}
