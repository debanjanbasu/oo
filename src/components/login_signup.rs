use dioxus::prelude::*;

#[component]
pub fn LoginSignup() -> Element {
    let mut username = use_signal(String::new);
    let mut password = use_signal(String::new);

    rsx! {
        div { class: "grid min-h-screen place-items-center p-4",
            fieldset { class: "fieldset w-full max-w-xs gap-2",
                div {
                    label { class: "input validator",
                        span { class: "icon-[line-md--person-twotone] opacity-70" }
                        input {
                            r#type: "text",
                            name: "username",
                            autocomplete: "username",
                            placeholder: "Username",
                            required: true,
                            minlength: "3",
                            maxlength: "256",
                            pattern: "[A-Za-z0-9_]{{3,256}}",
                            oninput: move |ev| username.set(ev.value()),
                        }
                    }
                    p { class: "validator-hint", "3-256 characters, alphanumeric and underscore only" }
                }

                div { class: "flex gap-2",
                    div { class: "grow",
                        label { class: "input validator grow",
                            span { class: "icon-[line-md--security-twotone] opacity-70" }
                            input {
                                r#type: "password",
                                name: "password",
                                autocomplete: "current-password",
                                placeholder: "Password",
                                required: true,
                                minlength: "8",
                                maxlength: "256",
                                pattern: r"(?=.*\d)(?=.*[a-z])(?=.*[A-Z])(?=.*[!@#$%^&*()_+-]).{{8,256}}",
                                oninput: move |ev| password.set(ev.value()),
                            }
                        }
                        p { class: "validator-hint",
                            "8-256 characters, including 0-9, a-z, A-Z, & [!@#$%^&*()_+-]"
                        }
                    }
                    button { class: "btn btn-secondary btn-square",
                        span { class: "icon-[line-md--account-add]" }
                    }
                }
            }
        }
    }
}
