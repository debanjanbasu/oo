//! Password change sub-component for the security settings page.

use crate::{
    storage::background_errors::report_nonfatal,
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
        ul { class: "list bg-base-200 rounded-box shadow-md text-[0.75rem]",
            li { class: "p-4 pb-0", "Account Password" }
            if matches!(draft.read().state, super::FormState::Saved) {
                li { class: "p-4 text-success text-center", "Password updated" }
            }
            li { class: "list-row",
                fieldset { class: "fieldset list-col-grow gap-2",
                    {
                        let d = draft.read();
                        let saved = d.state == super::FormState::Saved;
                        let is_error = !saved && matches!(d.state, super::FormState::Error { .. });
                        let cur_val = d.cur.clone();
                        let error_message = match d.state {
                            super::FormState::Error { message } => Some(message),
                            _ => None,
                        };
                        let val_class = if saved { "input input-sm w-full" } else { "input input-sm validator w-full" };
                        rsx! {
                            div { class: "w-full",
                                label {
                                    class: val_class,
                                    class: if is_error { "validator-error" },
                                    input {
                                        r#type: "password",
                                        placeholder: "Current Password",
                                        required: true,
                                        autocomplete: "current-password",
                                        value: cur_val,
                                        oninput: move |ev| {
                                            let mut d = draft.write();
                                            d.cur = ev.value();
                                            d.state = super::FormState::Editing;
                                        },
                                    }
                                }
                                p { class: "validator-hint",
                                    if let Some(message) = error_message {
                                        "{message.to_string()}"
                                    } else {
                                        "Required"
                                    }
                                }
                            }
                        }
                    }
                    {
                        let saved = matches!(draft.read().state, super::FormState::Saved);
                        let val_class = if saved { "input input-sm w-full" } else { "input input-sm validator w-full" };
                        rsx! {
                            div { class: "w-full",
                                label { class: val_class,
                                    input {
                                        r#type: "password",
                                        placeholder: "New Password",
                                        required: true,
                                        minlength: 8,
                                        maxlength: 256,
                                        autocomplete: "new-password",
                                        value: draft.read().next.clone(),
                                        oninput: move |ev| draft.write().next = ev.value(),
                                    }
                                }
                                p { class: "validator-hint", "8–256 characters with uppercase, lowercase, number, and special character" }
                            }
                        }
                    }
                    {
                        let d = draft.read();
                        let saved = d.state == super::FormState::Saved;
                        let pw_mismatch = !saved && !d.confirm.is_empty() && d.confirm != d.next;
                        let confirm_val = d.confirm.clone();
                        let val_class = if saved { "input input-sm w-full" } else { "input input-sm validator w-full" };
                        rsx! {
                            div { class: "w-full",
                                label {
                                    class: val_class,
                                    class: if pw_mismatch { "validator-error" },
                                    input {
                                        r#type: "password",
                                        placeholder: "Confirm Password",
                                        required: true,
                                        autocomplete: "new-password",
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
                                    Err(PasswordChangeError::IncorrectPassword) => {
                                        draft.write().state = super::FormState::Error {
                                            message: "Incorrect current password",
                                        };
                                    }
                                    Err(PasswordChangeError::InvalidNewPassword) => {
                                        draft.write().state = super::FormState::Error {
                                            message: "Use 8–256 characters with uppercase, lowercase, number, and special character",
                                        };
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
        }
    }
}
