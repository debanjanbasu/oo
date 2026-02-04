use dioxus::prelude::*;

#[component]
pub fn LoginSignup() -> Element {
    rsx! {
        div { class: "flex min-h-screen items-center justify-center",
            fieldset { class: "fieldset w-fit gap-2",
                input {
                    class: "input w-full",
                    name: "username",
                    autocomplete: "username",
                    placeholder: "Username",
                }
                div { class: "flex gap-2",
                    input {
                        class: "input grow",
                        r#type: "password",
                        name: "password",
                        autocomplete: "current-password",
                        placeholder: "Password",
                    }
                    button { class: "btn btn-secondary btn-square",
                        span { class: "icon-[line-md--account-add] size-5" }
                    }
                }
            }
        }
    }
}
