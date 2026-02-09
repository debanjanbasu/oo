use anyhow::Error;
use dioxus::prelude::*;

use crate::helpers::login_signup::{signup, validate_password, validate_username};

#[component]
pub fn LoginSignup() -> Element {
    let mut username = use_signal(String::new);
    let mut password = use_signal(String::new);
    let mut loading = use_signal(|| false);
    let mut signup_err = use_signal(|| None::<Error>);

    let is_valid = validate_username(&username.read()) && validate_password(&password.read());

    if let Some(err) = signup_err.write().take() {
        return Err(err.into());
    }

    rsx! {
        div { class: "grid min-h-dvh place-items-center p-4",
            fieldset { class: "fieldset w-full max-w-xs gap-2",
                div {
                    label { class: "input validator",
                        span { class: "icon-[line-md--person-twotone] opacity-70" }
                        input {
                            r#type: "text",
                            value: username,
                            name: "username",
                            autocomplete: "username",
                            placeholder: "Username",
                            required: true,
                            minlength: 3,
                            maxlength: 256,
                            oninput: move |ev| username.set(ev.value()),
                        }
                    }
                    p { class: "validator-hint", "3-256 characters" }
                }

                div { class: "flex gap-2",
                    div { class: "grow",
                        label { class: "input validator grow",
                            span { class: "icon-[line-md--security-twotone] opacity-70" }
                            input {
                                r#type: "password",
                                value: password,
                                name: "password",
                                autocomplete: "current-password",
                                placeholder: "Password",
                                required: true,
                                minlength: 8,
                                maxlength: 256,
                                pattern: r"(?=.*[0-9])(?=.*[a-z])(?=.*[A-Z])(?=.*[!@#$%\^&\*\(\)_\+\-]).{{8,256}}",
                                oninput: move |ev| password.set(ev.value()),
                            }
                        }
                        p { class: "validator-hint",
                            "8-256 characters, including 0-9, a-z, A-Z, & [!@#$%^&*()_+-]"
                        }
                    }
                    button {
                        class: "btn btn-secondary btn-square",
                        disabled: loading() || !is_valid,
                        onclick: move |_| async move {
                            loading.set(true);
                            if let Err(e) = signup(&username.read(), &password.read()).await {
                                signup_err.set(Some(e));
                            }
                            loading.set(false);
                        },
                        if loading() {
                            span { class: "icon-[line-md--loading-twotone-loop]" }
                        } else {
                            span { class: "icon-[line-md--account-add]" }
                        }
                    }
                }
            }
        }
    }
}
