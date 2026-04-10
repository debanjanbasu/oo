//! PIN change sub-component for the security settings page.

use crate::{
    USER,
    user::{self, validation::validate_pin},
};
use dioxus::prelude::*;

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

    rsx! {
                ul { class: "list bg-base-200 rounded-box shadow-md [font-size:0.75rem]",
                    li { class: "p-4 pb-0", "Device PIN" }
                    li { class: "list-row",
                        fieldset { class: "fieldset list-col-grow gap-2",
                            {
                                let d = draft.read();
                                rsx! {
                                    div { class: "w-full",
                                        label {
                                            class: "input input-sm validator w-full",
                                            class: if matches!(d.state, super::FormState::Error { .. }) { "validator-error" },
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
                                                    d.state = super::FormState::Editing;
                                                }
                                            }
                                        }
                                        p { class: "validator-hint",
                                            if matches!(d.state, super::FormState::Error { .. }) {
                                                "Incorrect current PIN"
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
                                rsx! {
                                    div { class: "w-full",
                                        label { class: "input input-sm validator w-full",
                                            input {
                                                r#type: "password",
                                                inputmode: "numeric",
                                                placeholder: "New PIN",
                                                required: true,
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
                                            class: "input input-sm validator w-full",
                                            class: if confirm_mismatch { "validator-error" },
                                            input {
                                                r#type: "password",
                                                inputmode: "numeric",
                                                placeholder: "Confirm PIN",
                                                required: true,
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
    button {
    class: "btn btn-sm btn-secondary w-full",
                                disabled: !can_submit(),
                                onclick: move |_| {
                                    let name = username();
                                    async move {
                                        let (cur, next) = {
                                            let d = draft.read();
                                            (d.cur.clone(), d.next.clone())
                                        };
                                        let bio = bio_enabled();
                                        draft.write().state = super::FormState::Submitting;
                                        if !user::verify_pin(&name, &cur).await? {
                                            draft.write().state = super::FormState::Error { message: "Incorrect current PIN" };
                                            return Ok(());
                                        }
                                        match user::update_security(&name, Some(&next), bio).await {
                                            Ok(updated) => {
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
                                                d.state = super::FormState::Saved;
                                            }
                                            Err(e) => {
                                                draft.write().state = super::FormState::Editing;
                                                return Err(e.into());
                                            }
                                        }
                                        Ok(())
                                    }
                                },
                                "Update PIN"
                            }
                        }
                    }
                    if matches!(draft.read().state, super::FormState::Saved) {
                        li { class: "p-4 text-success text-center", "PIN updated" }
                    }
                }
            }
}
