//! Password change sub-component for the security settings page.

use crate::{helpers::login_signup::validate_password, models::user};
use dioxus::prelude::*;

use super::CredentialDraft;

#[component]
pub(super) fn PasswordChange(username: ReadSignal<String>) -> Element {
    let mut draft = use_signal(CredentialDraft::default);

    let can_submit = use_memo(move || {
        let d = draft.read();
        !matches!(d.state, super::FormState::Submitting)
            && !d.cur.is_empty()
            && validate_password(&d.next)
            && !d.confirm.is_empty()
            && d.confirm == d.next
    });

    rsx! {
                ul { class: "list bg-base-100 rounded-box shadow-md",
                    li { class: "p-4 pb-0 tracking-wide", "Account Password" }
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
                                                placeholder: "Current Password",
                                                required: true,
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
                                                "Incorrect current password"
                                            } else {
                                                "Required"
                                            }
                                        }
                                    }
                                }
                            }
                            div { class: "w-full",
                                label { class: "input input-sm validator w-full",
                                    input {
                                        r#type: "password",
                                        placeholder: "New Password",
                                        required: true,
                                        minlength: 8,
                                        pattern: r"(?=.*[0-9])(?=.*[a-z])(?=.*[A-Z])(?=.*[!@#$%\^&\*\(\)_\+\-]).{{8,256}}",
                                        value: draft.read().next.clone(),
                                        oninput: move |ev| draft.write().next = ev.value()
                                    }
                                }
                                p { class: "validator-hint", "8+ chars, with digit, lower, upper & special" }
                            }
                            {
                                let d = draft.read();
                                let pw_mismatch = !d.confirm.is_empty() && d.confirm != d.next;
                                rsx! {
                                    div { class: "w-full",
                                        label {
                                            class: "input input-sm validator w-full",
                                            class: if pw_mismatch { "validator-error" },
                                            input {
                                                r#type: "password",
                                                placeholder: "Confirm Password",
                                                required: true,
                                                value: d.confirm.clone(),
                                                oninput: move |ev| {
                                                    draft.write().confirm = ev.value();
                                                },
                                            }
                                        }
                                        p { class: "validator-hint",
                                            if pw_mismatch {
                                                "Passwords do not match"
                                            } else {
                                                "Required"
                                            }
                                        }
                                    }
                                }
                            }
    button {
    class: "btn btn-secondary btn-sm w-full",
                                disabled: !can_submit(),
                                onclick: move |_| {
                                    let name = username();
                                    async move {
                                        let (cur, new_v) = {
                                            let d = draft.read();
                                            (d.cur.clone(), d.next.clone())
                                        };
                                        draft.write().state = super::FormState::Submitting;
                                        match user::change_password(&name, &cur, &new_v).await {
                                            Ok(()) => {
                                                let mut d = draft.write();
                                                d.cur.clear();
                                                d.next.clear();
                                                d.confirm.clear();
                                                d.state = super::FormState::Saved;
                                            }
                                            Err(e) if e.to_string().contains("Incorrect password") => {
                                                draft.write().state = super::FormState::Error { message: "Incorrect current password" };
                                            }
                                            Err(e) => {
                                                draft.write().state = super::FormState::Editing;
                                                dioxus::core::throw_error(e);
                                            }
                                        }
                                    }
                                },
                                "Update Password"
                            }
                        }
                    }
                    if matches!(draft.read().state, super::FormState::Saved) {
                        li { class: "p-4 text-success text-center", "Password updated" }
                    }
                }
            }
}
