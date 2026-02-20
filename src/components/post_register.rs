use crate::{
    models::user,
    router::{GateRoute, Route},
    USER,
};
use dioxus::prelude::*;

fn yyyymmdd_to_input(value: i32) -> String {
    if value <= 0 {
        return String::new();
    }
    let year = value / 10_000;
    let month = (value / 100) % 100;
    let day = value % 100;
    format!("{year:04}-{month:02}-{day:02}")
}

fn input_to_yyyymmdd(value: &str) -> Option<i32> {
    let digits: String = value.chars().filter(|c| *c != '-').collect();
    if digits.len() != 8 || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse::<i32>().ok()
}

fn validate_pin(pin: &str) -> bool {
    pin.len() == 6 && pin.chars().all(|c| c.is_ascii_digit())
}

#[component]
pub fn PostRegister() -> Element {
    let nav = use_navigator();

    use_effect(move || {
        match USER() {
            None => {
                let _ = nav.replace(GateRoute::LoginSignup);
            }
            Some(user) if !user.needs_onboarding() => {
                let _ = nav.replace(Route::default());
            }
            _ => {}
        }
    });

    let Some(current) = USER() else {
        return rsx! {
            div { class: "grid min-h-dvh place-items-center p-4",
                div { class: "prose text-center",
                    h2 { "No user session" }
                    p { "Return to the login screen." }
                }
            }
        };
    };

    let username = current.username().to_string();
    let session_keypair = current.keypair.clone();
    let mut dob = use_signal(|| yyyymmdd_to_input(current.dob_yyyymmdd()));
    let mut pin = use_signal(|| current.pin().to_string());
    let mut terms = use_signal(|| current.terms_accepted());
    let mut biometrics = use_signal(|| current.biometrics_enabled());
    let mut saving = use_signal(|| false);

    let is_valid = use_memo(move || {
        terms()
            && validate_pin(&pin.read())
            && input_to_yyyymmdd(&dob.read()).is_some()
    });

    rsx! {
        div { class: "grid min-h-dvh place-items-center p-4",
            div { class: "w-full max-w-md",
                div { class: "prose mb-6",
                    h2 { "Finish Setup" }
                    p { "Welcome, " strong { "{username}" } ". Before continuing:" }
                }

                fieldset { class: "fieldset gap-4",
                    label { class: "label cursor-pointer gap-3",
                        input {
                            r#type: "checkbox",
                            class: "checkbox",
                            checked: terms,
                            oninput: move |ev| terms.set(ev.checked()),
                        }
                        span { "I accept the license/terms" }
                    }

                    label { class: "label flex flex-col items-start gap-2",
                        span { class: "label-text", "Date of birth" }
                        input {
                            r#type: "date",
                            class: "input input-bordered w-full",
                            value: dob,
                            oninput: move |ev| dob.set(ev.value()),
                        }
                    }

                    label { class: "label flex flex-col items-start gap-2",
                        span { class: "label-text", "PIN (6 digits)" }
                        input {
                            r#type: "password",
                            inputmode: "numeric",
                            class: "input input-bordered w-full",
                            maxlength: 6,
                            value: pin,
                            oninput: move |ev| pin.set(ev.value()),
                        }
                    }

                    label { class: "label cursor-pointer gap-3",
                        input {
                            r#type: "checkbox",
                            class: "checkbox",
                            checked: biometrics,
                            oninput: move |ev| biometrics.set(ev.checked()),
                        }
                        span { "Enable biometrics (optional)" }
                    }

                    button {
                        class: "btn btn-primary w-full",
                        disabled: saving() || !is_valid(),
                        onclick: move |_| {
                            let username = username.clone();
                            let session_keypair = session_keypair.clone();
                            let nav = nav;
                            async move {
                                saving.set(true);
                                let dob_value = input_to_yyyymmdd(&dob.read()).unwrap_or_default();
                                let mut updated = user::update_onboarding(
                                    &username,
                                    dob_value,
                                    pin(),
                                    terms(),
                                    biometrics(),
                                )
                                .await?;
                                if updated.keypair.is_none() {
                                    updated.keypair = session_keypair;
                                }
                                let needs_onboarding = updated.needs_onboarding();
                                USER.with_mut(|state| *state = Some(updated));
                                if !needs_onboarding {
                                    let _ = nav.replace(Route::default());
                                }
                                saving.set(false);
                                Ok(())
                            }
                        },
                        if saving() {
                            span { class: "icon-[line-md--loading-twotone-loop]" }
                            "Saving"
                        } else {
                            "Continue"
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn PostRegisterCatchAll(route: Vec<String>) -> Element {
    let nav = use_navigator();
    let _ = route;

    use_effect(move || {
        match USER() {
            Some(user) if user.needs_onboarding() => {
                let _ = nav.replace(GateRoute::PostRegister);
            }
            _ => {
                let _ = nav.replace(GateRoute::LoginSignup);
            }
        }
    });

    rsx! { div { class: "grid min-h-dvh place-items-center", "Redirecting..." } }
}
