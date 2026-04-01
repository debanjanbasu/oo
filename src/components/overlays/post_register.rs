//! Post-registration onboarding wizard.
//! Consolidates form state into a single signal for simplicity and performance.

use crate::{
    components::shared::CenteredPage,
    helpers::{
        biometric,
        post_register::{input_to_yyyymmdd, validate_dob, validate_pin, yyyymmdd_to_input},
    },
    models::user,
    router::Route,
    USER,
};
use dioxus::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Step {
    #[default]
    Terms,
    Dob,
    Pin,
    Biometrics,
}

/// Accumulated form state for the four-step onboarding wizard.
struct OnboardingDraft {
    dob: String,
    dob_confirmed: bool,
    pin: String,
    terms: bool,
    biometric_verified: bool,
}

#[component]
pub fn PostRegister() -> Element {
    let is_bio_available = biometric::can_check();

    let (username, has_existing_pin, initial_draft) = {
        let user_guard = USER.read();
        let Some(ref current) = *user_guard else {
            return rsx! { "No session found" };
        };
        (
            current.username().to_string(),
            current.has_pin(),
            OnboardingDraft {
                dob: yyyymmdd_to_input(current.dob_yyyymmdd()),
                dob_confirmed: current.dob_yyyymmdd() != 0,
                pin: String::new(),
                terms: current.terms_accepted(),
                biometric_verified: current.biometrics_enabled(),
            },
        )
    };

    let draft = use_signal(|| initial_draft);

    let is_pin_valid = use_memo(move || has_existing_pin || validate_pin(&draft.read().pin));
    let dob_error = use_memo(move || {
        let dob_str = &draft.read().dob;
        input_to_yyyymmdd(dob_str).and_then(validate_dob)
    });
    // PIN is always required as fallback; biometric is optional on top.
    let is_security_satisfied = is_pin_valid;
    let can_continue = use_memo(move || {
        let d = draft.read();
        d.terms && d.dob_confirmed && dob_error().is_none() && is_security_satisfied()
    });

    let active_step = use_signal(|| {
        let d = draft.read();
        if !d.terms {
            Step::Terms
        } else if !d.dob_confirmed {
            Step::Dob
        } else if !is_pin_valid() {
            Step::Pin
        } else if is_bio_available && !d.biometric_verified {
            Step::Biometrics
        } else {
            Step::Terms
        }
    });

    let save_error = use_signal(|| None::<String>);
    let submitting = use_signal(|| false);

    let (terms, dob, dob_confirmed, pin, biometric_verified, dob_yyyymmdd) = {
        let d = draft.read();
        (
            d.terms,
            d.dob.clone(),
            d.dob_confirmed,
            d.pin.clone(),
            d.biometric_verified,
            input_to_yyyymmdd(&d.dob),
        )
    };
    let dob_confirmation_disabled = dob_yyyymmdd.is_none() || dob_error().is_some();

    rsx! {
        CenteredPage {
            div { class: "w-full max-w-md text-xs",
                Header { username: username.clone() }

                div { class: "join join-vertical rounded-box shadow-md bg-base-100 w-full",
                    TermsStep { terms, draft, active_step }
                    DobStep {
                        dob,
                        dob_confirmed,
                        dob_error: dob_error(),
                        dob_confirmation_disabled,
                        draft,
                        active_step,
                    }
                    PinStep {
                        pin,
                        is_pin_valid: is_pin_valid(),
                        is_bio_available,
                        draft,
                        active_step,
                    }
                    if is_bio_available {
                        BiometricsStep {
                            biometric_verified,
                            draft,
                            active_step,
                        }
                    }
                }

                CompleteSetupButton {
                    can_continue: can_continue(),
                    submitting,
                    username,
                    draft,
                    save_error,
                }

                if let Some(ref err) = *save_error.read() {
                    p { class: "text-error text-center mt-2", "{err}" }
                }
            }
        }
    }
}

#[component]
fn Header(username: String) -> Element {
    rsx! {
        div { class: "text-center",
            h1 { class: "text-base font-bold tracking-tight mb-4", "Finish Setup" }
            p { class: "text-base-content/60",
                "Welcome, "
                strong { class: "text-base-content font-bold", "{username}" }
            }
        }
    }
}

#[component]
fn TermsStep(terms: bool, draft: Signal<OnboardingDraft>, active_step: Signal<Step>) -> Element {
    rsx! {
        StepCollapse {
            title: "Terms of Service & Privacy Policy",
            step: Step::Terms,
            active_step,
            completed: terms,
            div { class: "space-y-3",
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
            div {
                label { class: "label cursor-pointer gap-4 mt-3 validator",
                    input {
                        r#type: "checkbox",
                        class: "checkbox checkbox-sm checkbox-primary",
                        required: true,
                        checked: terms,
                        oninput: move |ev| {
                            draft.write().terms = ev.checked();
                            if ev.checked() {
                                active_step.set(Step::Dob);
                            }
                        },
                    }
                    "I accept the terms and conditions"
                }
                p { class: "validator-hint", "Please accept terms" }
            }
        }
    }
}

#[component]
fn DobStep(
    dob: String,
    dob_confirmed: bool,
    dob_error: Option<&'static str>,
    dob_confirmation_disabled: bool,
    draft: Signal<OnboardingDraft>,
    active_step: Signal<Step>,
) -> Element {
    rsx! {
        StepCollapse {
            title: "Date of Birth",
            step: Step::Dob,
            active_step,
            completed: dob_confirmed,
            label { class: "input input-sm validator w-full",
                input {
                    r#type: "date",
                    required: true,
                    value: dob,
                    onchange: move |ev| {
                        let mut d = draft.write();
                        d.dob = ev.value();
                        d.dob_confirmed = false;
                    },
                }
            }
            if let Some(err) = dob_error {
                p { class: "text-error mt-1", "{err}" }
            } else {
                p { class: "validator-hint", "Required" }
            }
            div {
                label { class: "label cursor-pointer gap-4 mt-3 validator",
                    input {
                        r#type: "checkbox",
                        class: "checkbox checkbox-sm checkbox-primary",
                        required: true,
                        checked: dob_confirmed,
                        disabled: dob_confirmation_disabled,
                        oninput: move |ev| {
                            draft.write().dob_confirmed = ev.checked();
                            if ev.checked() {
                                active_step.set(Step::Pin);
                            }
                        },
                    }
                    "I confirm my date of birth"
                }
                p { class: "validator-hint", "Please confirm" }
            }
        }
    }
}

#[component]
fn PinStep(
    pin: String,
    is_pin_valid: bool,
    is_bio_available: bool,
    draft: Signal<OnboardingDraft>,
    active_step: Signal<Step>,
) -> Element {
    rsx! {
        StepCollapse {
            title: "Security PIN",
            step: Step::Pin,
            active_step,
            completed: is_pin_valid,
            div { class: "space-y-2",
                p {
                    "Create a PIN (6+ digits) for secure access. This is required even if you use biometrics."
                }
                label { class: "input input-sm validator w-full",
                    input {
                        r#type: "password",
                        inputmode: "numeric",
                        placeholder: "PIN",
                        required: true,
                        pattern: "[0-9]{{6,}}",
                        value: pin,
                        oninput: move |ev| {
                            draft.write().pin = ev.value();
                            if validate_pin(&ev.value()) && is_bio_available {
                                active_step.set(Step::Biometrics);
                            }
                        },
                    }
                }
                p { class: "validator-hint", "6 or more digits" }
            }
        }
    }
}

#[component]
fn BiometricsStep(
    biometric_verified: bool,
    draft: Signal<OnboardingDraft>,
    active_step: Signal<Step>,
) -> Element {
    rsx! {
        StepCollapse {
            title: "Biometric Identity",
            step: Step::Biometrics,
            active_step,
            completed: biometric_verified,
            div { class: "flex items-center gap-4",
                div { class: "list-col-grow",
                    p {
                        "Your device supports secure biometrics. Please verify to enable secure access."
                    }
                    if biometric_verified {
                        p { class: "text-success font-semibold mt-1", "Identity Verified ✓" }
                    }
                }
                button {
                    class: "btn btn-secondary btn-sm btn-circle",
                    disabled: biometric_verified,
                    onclick: move |_| async move {
                        if biometric::authenticate_async("Verify Identity").await {
                            draft.write().biometric_verified = true;
                        }
                    },
                    span { class: "icon-[line-md--emoji-smile-twotone]" }
                }
            }
        }
    }
}

#[component]
fn CompleteSetupButton(
    can_continue: bool,
    submitting: Signal<bool>,
    username: String,
    draft: Signal<OnboardingDraft>,
    mut save_error: Signal<Option<String>>,
) -> Element {
    let nav = use_navigator();

    rsx! {
        button {
            class: "btn btn-secondary btn-sm w-full mt-6",
            disabled: !can_continue || submitting(),
            onclick: move |_| {
                let name = username.clone();
                async move {
                    submitting.set(true);
                    let (dob_val, pin_val, terms, bio) = {
                        let d = draft.read();
                        (
                            input_to_yyyymmdd(&d.dob).unwrap_or_default(),
                            d.pin.clone(),
                            d.terms,
                            d.biometric_verified,
                        )
                    };
                    let existing_keypair = USER.read().as_ref().and_then(|u| u.keypair.clone());

                    match user::update_onboarding(&name, dob_val, &pin_val, terms, bio).await {
                        Ok(mut updated) => {
                            if updated.keypair.is_none() {
                                updated.keypair = existing_keypair;
                            }
                            let needs = updated.needs_onboarding();
                            USER.with_mut(|state| *state = Some(updated));
                            if !needs {
                                nav.replace(Route::default());
                            }
                            save_error.set(None);
                        }
                        Err(e) => {
                            save_error.set(Some(e.to_string()));
                        }
                    }
                    submitting.set(false);
                }
            },
            "Complete Setup"
        }
    }
}

#[component]
fn StepCollapse(
    title: &'static str,
    step: Step,
    mut active_step: Signal<Step>,
    completed: bool,
    children: Element,
) -> Element {
    rsx! {
        div { class: "collapse collapse-arrow join-item border-b border-base-content/5",
            input {
                r#type: "radio",
                name: "onboarding",
                checked: active_step() == step,
                onchange: move |_| active_step.set(step),
            }
            div { class: "collapse-title text-sm font-semibold",
                if completed {
                    "✓ {title}"
                } else {
                    "{title}"
                }
            }
            div { class: "collapse-content space-y-2 pb-2", {children} }
        }
    }
}

/// Catch-all route handler: renders `PostRegister` for any unrecognised path.
#[component]
pub fn PostRegisterCatchAll(route: Vec<String>) -> Element {
    let _ = route;
    rsx! {
        PostRegister {}
    }
}
