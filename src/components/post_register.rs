use crate::{
    USER,
    helpers::biometric::MockBiometricService,
    models::user,
    router::{AuthRoute, Route},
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
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Step {
    #[default]
    Terms,
    Dob,
    Pin,
    Biometrics,
}
#[component]
pub fn PostRegister() -> Element {
    let nav = use_navigator();
    use_effect(move || match *USER.read() {
        None => {
            let _ = nav.replace(AuthRoute::default());
        }
        Some(ref user) if !user.needs_onboarding() => {
            let _ = nav.replace(Route::default());
        }
        _ => {}
    });
    let user_guard = USER.read();
    let Some(ref current) = *user_guard else {
        drop(user_guard);
        return rsx! {
            div { class: "grid min-h-dvh place-items-center p-4",
                div { class: "text-center",
                    h2 { class: "text-xl font-bold", "No user session" }
                    p { class: "opacity-70", "Return to the login screen." }
                }
            }
        };
    };
    let username = use_signal(|| current.username().to_string());
    let session_keypair = use_signal(|| current.keypair.clone());
    let mut dob = use_signal(|| yyyymmdd_to_input(current.dob_yyyymmdd()));
    let mut pin = use_signal(|| current.pin().to_string());
    let mut terms = use_signal(|| current.terms_accepted());
    let mut biometrics = use_signal(|| current.biometrics_enabled());
    let mut saving = use_signal(|| false);
    let mut active_step = use_signal(|| {
        if current.terms_accepted() {
            if input_to_yyyymmdd(&yyyymmdd_to_input(current.dob_yyyymmdd())).is_none() {
                Step::Dob
            } else if !validate_pin(current.pin()) {
                Step::Pin
            } else {
                Step::Biometrics
            }
        } else {
            Step::Terms
        }
    });
    drop(user_guard);
    let is_valid = use_memo(move || {
        terms() && validate_pin(&pin.read()) && input_to_yyyymmdd(&dob.read()).is_some()
    });
    rsx! {
        div { class: "grid min-h-dvh place-items-center p-4",
            div { class: "w-full max-w-md",
                div { class: "text-center mb-6",
                    h1 { class: "text-2xl font-bold mb-2", "Finish Setup" }
                    p { class: "opacity-70",
                        "Welcome, "
                        strong { "{username}" }
                    }
                }
                div { class: "join join-vertical rounded-2xl w-full",
                    div { class: "collapse collapse-arrow join-item border border-base-300",
                        input {
                            r#type: "radio",
                            name: "post_register_accordion",
                            checked: active_step() ==
                                    Step::Terms,
                            onchange: move |_| active_step.set(Step::Terms),
                        }
                        div { class: "collapse-title font-semibold",
                            if terms() {
                                "✓ Terms of Service & Privacy Policy"
                            } else {
                                "Terms of Service & Privacy Policy"
                            }
                        }
                        div { class: "collapse-content text-sm",
                            div { class: "space-y-3 mb-4",
                                p {
                                    "By proceeding with registration, you acknowledge and agree to our Terms of Service and Privacy Policy."
                                }
                                p {
                                    "We emphasize that we do not collect any personally identifiable information (PII) from users. The platform operates through a network of volunteers, and we cannot endorse or control all user contributions or content."
                                }
                                p {
                                    "You are solely responsible for your conduct on the network and must interact with all users respectfully. We disclaim all liability for any damages, losses, or harm arising from your use of the platform."
                                }
                            }
                            label { class: "flex items-center gap-4 cursor-pointer",
                                input {
                                    r#type: "checkbox",
                                    class: "checkbox checkbox-primary",
                                    checked: terms,
                                    oninput: move
                                            | ev | { terms.set(ev.checked()); if ev.checked() { active_step.set(Step::Dob); }
                                        terms.set(ev.checked());
                                        if ev.checked() {
                                            active_step.set(Step::Dob);
                                        }
                                        terms.set(ev.checked());
                                        if ev.checked() {
                                            active_step.set(Step::Dob);
                                        }
                                    },
                                }
                                "I accept the terms and conditions"
                            }
                        }
                    }
                    div { class: "collapse collapse-arrow join-item border border-base-300",
                        input {
                            r#type: "radio",
                            name: "post_register_accordion",
                            checked: active_step() == Step::Dob,
                            onchange: move |_| active_step.set(Step::Dob),
                        }
                        div { class: "collapse-title font-semibold",
                            if input_to_yyyymmdd(&dob.read()).is_some() {
                                "✓ Date of Birth"
                            } else {
                                "Date of Birth"
                            }
                        }
                        div { class: "collapse-content text-sm",
                            p { class: "mb-3",
                                "Your date of birth is used for account recovery and verification purposes."
                            }
                            label { class: "input validator w-full",
                                input {
                                    r#type: "date",
                                    value: dob,
                                    required: true,
                                    oninput: move |ev| {
                                        dob.set(ev.value());
                                        if input_to_yyyymmdd(&ev.value()).is_some() {
                                            active_step.set(Step::Pin);
                                        }
                                    },
                                }
                            }
                            p { class: "validator-hint mt-1",
                                if dob.read().is_empty() {
                                    "Required"
                                } else if input_to_yyyymmdd(&dob.read()).is_none() {
                                    "Invalid date"
                                } else {
                                    ""
                                }
                            }
                        }
                    }
                    div { class: "collapse collapse-arrow join-item border border-base-300",
                        input {
                            r#type: "radio",
                            name: "post_register_accordion",
                            checked: active_step() ==
                                    Step::Pin,
                            onchange: move |_| active_step.set(Step::Pin),
                        }
                        div { class: "collapse-title font-semibold",
                            if validate_pin(&pin.read()) {
                                "✓ Create PIN"
                            } else {
                                "Create PIN"
                            }
                        }
                        div { class: "collapse-content text-sm",
                            p { class: "mb-3",
                                "Create a 6-digit PIN for secure access to your account."
                            }
                            label { class: "input validator w-full",
                                input {
                                    r#type: "password",
                                    inputmode: "numeric",
                                    maxlength: 6,
                                    value: pin,
                                    required: true,
                                    pattern: "[0-9]{6}",
                                    oninput: move
                                            | ev | pin.set(ev.value()),
                                }
                            }
                            p { class: "validator-hint mt-1",
                                if pin.read().is_empty() {
                                    "Required"
                                } else if !validate_pin(&pin.read()) {
                                    "Must be 6 digits"
                                } else {
                                    ""
                                }
                            }
                        }
                    }
                    if MockBiometricService::can_check() {
                        div { class: "collapse collapse-arrow join-item border border-base-300",
                            input {
                                r#type: "radio",
                                name: "post_register_accordion",
                                checked: active_step() ==
                                        Step::Biometrics,
                                onchange: move |_| active_step.set(Step::Biometrics),
                            }
                            div { class: "collapse-title font-semibold", "Biometric Authentication" }
                            div { class: "collapse-content text-sm",
                                p { class: "mb-3",
                                    "Enable biometric authentication (fingerprint or facial recognition) for secure and convenient access."
                                }
                                label { class: "flex items-center gap-4 cursor-pointer",
                                    input {
                                        r#type: "checkbox",
                                        class: "checkbox checkbox-primary",
                                        checked: biometrics,
                                        oninput: move |ev| biometrics.set(ev.checked()),
                                    }
                                    "Enable biometrics"
                                }
                            }
                        }
                    }
                    div { class: "p-4",
                        button {
                            class: "btn btn-primary w-full",
                            disabled: saving() ||
                                    ! is_valid(),
                            onclick: {
                                move |_| {
                                    async move {
                                        saving.set(true);
                                        let dob_value = input_to_yyyymmdd(&dob.read()).unwrap_or_default();
                                        let mut updated = user::update_onboarding(
                                                &username.read(),
                                                dob_value,
                                                pin(),
                                                terms(),
                                                biometrics(),
                                            )
                                            .await?;
                                        if updated.keypair.is_none() {
                                            updated.keypair.clone_from(&session_keypair.read());
                                        }
                                        let needs_onboarding = updated.needs_onboarding();
                                        USER.with_mut(|state| *state = Some(updated));
                                        if !needs_onboarding {
                                            let _ = nav.replace(Route::default());
                                        }
                                        saving.set(false);
                                        Ok(())
                                    }
                                }
                            },
                            if saving() {
                                span { class: "icon-[line-md--loading-twotone-loop]" }
                                "Saving..."
                            } else {
                                "Continue"
                            }
                        }
                    }
                }
            }
        }
    }
}
