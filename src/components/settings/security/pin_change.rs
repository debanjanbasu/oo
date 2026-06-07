use crate::user::{self, password::PinVerifyResult, validation::validate_pin};
use dioxus::{logger::tracing::warn, prelude::*};

use super::CredentialDraft;

#[component]
pub(super) fn PinChange(username: ReadSignal<String>, bio_enabled: Memo<bool>) -> Element {
    let mut draft = use_signal(CredentialDraft::default);
    let mismatch = use_memo(move || {
        let d = draft.read();
        !d.confirm.is_empty() && d.confirm != d.next
    });
    let can_submit = use_memo(move || {
        let d = draft.read();
        !matches!(d.state, super::FormState::Submitting)
            && validate_pin(&d.cur)
            && validate_pin(&d.next)
            && !d.confirm.is_empty()
            && d.confirm == d.next
    });

    use_effect(move || {
        if !can_submit() {
            return;
        }
        let (cur, next) = {
            let d = draft.read();
            (d.cur.clone(), d.next.clone())
        };
        let name = username();
        let bio = bio_enabled();
        draft.write().state = super::FormState::Submitting;
        spawn(async move {
            match user::verify_pin(&name, &cur).await {
                Ok(PinVerifyResult::Verified) => {}
                Ok(PinVerifyResult::Incorrect { .. }) => {
                    draft.write().state = super::FormState::Error {
                        message: "Current PIN is incorrect",
                    };
                    return;
                }
                Ok(PinVerifyResult::Cooldown { .. }) => {
                    draft.write().state = super::FormState::Error {
                        message: "Too many attempts. Wait for the PIN cooldown to expire.",
                    };
                    return;
                }
                Ok(PinVerifyResult::Exhausted) => {
                    draft.write().state = super::FormState::Error {
                        message: "PIN verification is locked. Sign out and try again.",
                    };
                    return;
                }
                Err(e) => {
                    warn!("Failed to verify current PIN for {name}: {e:#}");
                    draft.write().state = super::FormState::Error {
                        message: "Unable to verify the current PIN right now. Please try again.",
                    };
                    return;
                }
            }
            match user::update_security(&name, Some(&next), bio).await {
                Ok(updated) => {
                    crate::session::phase::mutate_authenticated_user(|u| {
                        u.set_pin_hash(updated.pin_hash());
                        u.set_biometrics_enabled(updated.biometrics_enabled());
                    });
                    let mut d = draft.write();
                    d.cur.clear();
                    d.next.clear();
                    d.confirm.clear();
                    d.state = super::FormState::Saved;
                }
                Err(_) => {
                    draft.write().state = super::FormState::Error {
                        message: "Failed to update PIN. Please try again.",
                    };
                }
            }
        });
    });

    rsx! {
        ul { class: "list bg-base-200 rounded-box shadow-md [font-size:0.75rem]",
            li { class: "p-4 pb-0", "Device PIN" }
            li { class: "list-row",
                fieldset { class: "fieldset list-col-grow gap-2",
                    {
                        let d = draft.read();
                        let saved = d.state == super::FormState::Saved;
                        let is_error = !saved && matches!(d.state, super::FormState::Error { .. });
                        let error_message = match d.state {
                            super::FormState::Error { message } => Some(message),
                            _ => None,
                        };
                        let label_class = if saved {
                            "input input-sm w-full"
                        } else if is_error {
                            "input input-sm validator w-full validator-error"
                        } else {
                            "input input-sm validator w-full"
                        };
                        rsx! {
                            div { class: "w-full",
                                label {
                                    class: label_class,
                                    input {
                                        r#type: "password",
                                        inputmode: "numeric",
                                        placeholder: "Current PIN",
                                        required: true,
                                        minlength: 6,
                                        pattern: "[0-9]{{6,}}",
                                        value: d.cur.clone(),
                                        oninput: move |ev| {
                                            let mut d = draft.write();
                                            d.cur = ev.value();
                                            d.state = super::FormState::Editing;
                                        }
                                    }
                                }
                                p { class: "validator-hint",
                                    if let Some(message) = error_message {
                                        "{message.to_string()}"
                                    } else {
                                        "6 or more digits"
                                    }
                                }
                            }
                        }
                    }
                    {
                        let d = draft.read();
                        let next_val = d.next.clone();
                        let confirm_val = d.confirm.clone();
                        let confirm_mismatch = mismatch();
                        let new_pin_class = if d.state == super::FormState::Saved { "input input-sm w-full" } else { "input input-sm validator w-full" };
                        let confirm_class = if d.state == super::FormState::Saved {
                            "input input-sm w-full"
                        } else if confirm_mismatch {
                            "input input-sm validator w-full validator-error"
                        } else {
                            "input input-sm validator w-full"
                        };
                        rsx! {
                            div { class: "w-full",
                                label { class: new_pin_class,
                                    input {
                                        r#type: "password",
                                        inputmode: "numeric",
                                        placeholder: "New PIN",
                                        required: true,
                                        minlength: 6,
                                        pattern: "[0-9]{{6,}}",
                                        value: next_val,
                                        oninput: move |ev| {
                                            let mut d = draft.write();
                                            d.next = ev.value();
                                            d.state = super::FormState::Editing;
                                        }
                                    }
                                }
                                p { class: "validator-hint", "6 or more digits" }
                            }
                            div { class: "w-full",
                                label {
                                    class: confirm_class,
                                    input {
                                        r#type: "password",
                                        inputmode: "numeric",
                                        placeholder: "Confirm PIN",
                                        required: true,
                                        minlength: 6,
                                        pattern: "[0-9]{{6,}}",
                                        value: confirm_val,
                                        oninput: move |ev| {
                                            draft.write().confirm = ev.value();
                                        },
                                    }
                                }
                                p { class: "validator-hint",
                                    if confirm_mismatch {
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
            if matches!(draft.read().state, super::FormState::Saved) {
                li { class: "p-4 text-success text-center", "PIN updated" }
            }
        }
    }
}