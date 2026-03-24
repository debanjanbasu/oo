//! Password change sub-component for the security settings page.

use crate::{helpers::login_signup::validate_password, models::user};
use dioxus::prelude::*;

#[derive(Default)]
struct PwDraft {
    cur: String,
    new_pw: String,
    confirm: String,
    saved: bool,
    cur_invalid: bool,
}

#[component]
pub(super) fn PasswordChange(username: ReadSignal<String>) -> Element {
    let mut draft = use_signal(PwDraft::default);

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
                                    class: if d.cur_invalid { "validator-error" },
                                    input {
                                        r#type: "password",
                                        placeholder: "Current Password",
                                        required: true,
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
                                value: draft.read().new_pw.clone(),
                                oninput: move |ev| draft.write().new_pw = ev.value()
                            }
                        }
                        p { class: "validator-hint", "8+ chars, with digit, lower, upper & special" }
                    }
                    {
                        let d = draft.read();
                        let pw_mismatch = !d.confirm.is_empty() && d.confirm != d.new_pw;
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
                                        onblur: move |_| {
                                        spawn(async move {
                                            let (cur, new_v, confirm) = {
                                                let d = draft.read();
                                                (d.cur.clone(), d.new_pw.clone(), d.confirm.clone())
                                            };
                                            if cur.is_empty() || !validate_password(&new_v) || confirm != new_v {
                                                return;
                                            }
                                            match user::change_password(&username(), &cur, &new_v).await {
                                                Ok(()) => {
                                                    let mut d = draft.write();
                                                    d.cur.clear();
                                                    d.new_pw.clear();
                                                    d.confirm.clear();
                                                    d.saved = true;
                                                    d.cur_invalid = false;
                                                }
                                                Err(e) if e.to_string().contains("Incorrect password") => {
                                                    draft.write().cur_invalid = true;
                                                }
                                                Err(e) => dioxus::core::throw_error(e),
                                            }
                                        });
                                    }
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
                }
            }
            if draft.read().saved {
                li { class: "p-4 text-success text-center", "Password updated ✓" }
            }
        }
    }
}
