use dioxus::prelude::*;

#[component]
pub fn LoginSignup() -> Element {
    rsx! {
        div { class: "flex min-h-screen items-center justify-center",
            fieldset { class: "fieldset w-fit gap-4",
                input {
                    class: "input w-full",
                    r#type: "text",
                    name: "username",
                    autocomplete: "username",
                    placeholder: "Username",
                }
                label { class: "input flex items-center gap-2 pr-0",
                    input {
                        class: "grow",
                        r#type: "password",
                        name: "password",
                        autocomplete: "current-password",
                        placeholder: "Password",
                    }
                    button { class: "btn btn-square",
                        span { class: "icon-[line-md--account-add] size-5" }
                    }
                }
            }
        }
    }
}
