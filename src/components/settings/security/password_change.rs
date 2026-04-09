//! Password change sub-component for the security settings page.

use crate::{
    helpers::sync::background_errors::report_nonfatal,
    user::validation::validate_password,
    user::{self, password::PasswordChangeError},
};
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
                ul { class: "list bg-base-200 rounded-box shadow-md [font-size:0.75rem]",
                    li { class: "p-4 pb-0", "Account Password" }
                    li { class: "list-row",
                        fieldset { class: "fieldset list-col-grow gap-2",
                            {
                                let d = draft.read();
                                let is_error = matches!(d.state, super::FormState::Error { .. });
                                let cur_val = d.cur.clone();
                                let error_message = match d.state {
                                    super::FormState::Error { message } => Some(message),
                                    _ => None,
                                };
                                rsx! {
                                    div { class: "w-full",
                                        label {
                                            class: "input input-sm validator w-full",
                                            class: if is_error { "validator-error" },
                                            input {
                                                r#type: "password",
                                                placeholder: "Current Password",
                                                required: true,
                                                value: cur_val,
                                                oninput: move |ev| {
                                                    let mut d = draft.write();
                                                    d.cur = ev.value();
                                                    d.state = super::FormState::Editing;
                                                }
                                            }
                                        }
                                        p { class: "validator-hint",
                                            if let Some(message) = error_message {
                                                "{message}"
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
                                let confirm_val = d.confirm.clone();
                                rsx! {
                                    div { class: "w-full",
                                        label {
                                            class: "input input-sm validator w-full",
                                            class: if pw_mismatch { "validator-error" },
                                            input {
                                                r#type: "password",
                                                placeholder: "Confirm Password",
                                                required: true,
                                                value: confirm_val,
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
    class: "btn btn-sm btn-secondary w-full",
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
                                            Err(e) if e.downcast_ref::<PasswordChangeError>().is_some() => {
                                                draft.write().state = super::FormState::Error { message: "Incorrect current password" };
                                            }
                                            Err(e) => {
                                                report_nonfatal(
                                                    "settings.password_change",
                                                    "Password update failed",
                                                    format!("{name}: {e}"),
                                                );
                                                draft.write().state = super::FormState::Error {
                                                    message: "Unable to update password right now. Please try again.",
                                                };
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
