//! Post-registration onboarding wizard.
//! Consolidates form state into a single signal for simplicity and performance.

use crate::{
    components::shared::CenteredPage,
    helpers::{
        biometric,
        post_register::{input_to_yyyymmdd, validate_dob, validate_pin, yyyymmdd_to_input},
        sync::background_errors::report_nonfatal,
    },
    models::user,
    router::Route,
    USER,
};
use dioxus::prelude::*;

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

    let user_info = use_memo(move || {
        let guard = USER.read();
        guard.as_ref().map(|u| {
            (
                u.username().to_string(),
                u.has_pin(),
                u.dob_yyyymmdd(),
                u.terms_accepted(),
                u.biometrics_enabled(),
            )
        })
    });

    let Some((username, has_existing_pin, dob_yyyymmdd_val, terms_accepted, biometrics_enabled)) =
        user_info()
    else {
        return rsx! { "No session found" };
    };

    let draft = use_signal(|| OnboardingDraft {
        dob: yyyymmdd_to_input(dob_yyyymmdd_val),
        dob_confirmed: dob_yyyymmdd_val != 0,
        pin: String::new(),
        terms: terms_accepted,
        biometric_verified: biometrics_enabled,
    });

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

    let save_error = use_signal(|| None::<String>);
    let submitting = use_signal(|| false);

    let (terms, dob_confirmed, biometric_verified, dob_yyyymmdd) = {
        let d = draft.read();
        (
            d.terms,
            d.dob_confirmed,
            d.biometric_verified,
            input_to_yyyymmdd(&d.dob),
        )
    };
    let dob_confirmation_disabled = dob_yyyymmdd.is_none() || dob_error().is_some();
    let pin_valid = is_pin_valid();

    // Calculate which step should be open based on progress
    let terms_open = !terms;
    let dob_open = terms && !dob_confirmed;
    let pin_open = terms && dob_confirmed && !pin_valid;
    let bio_open = terms && dob_confirmed && pin_valid && is_bio_available && !biometric_verified;

    rsx! {
        CenteredPage {
            div { class: "w-full max-w-sm",
                div { class: "text-center",
                    h1 { class: "mb-4", "Finish Setup" }
                    p { class: "text-base-content/60",
                        "Welcome, "
                        strong { class: "text-base-content", "{username}" }
                    }
                }

                div { class: "join join-vertical rounded-box shadow-md bg-base-200 w-full",
                    TermsStep { terms, draft, open: terms_open }
                    DobStep {
                        dob_confirmed,
                        dob_error: dob_error(),
                        dob_confirmation_disabled,
                        draft,
                        open: dob_open,
                    }
                    PinStep {
                        is_pin_valid: is_pin_valid(),
                        is_bio_available,
                        draft,
                        open: pin_open,
                    }
                    if is_bio_available {
                        BiometricsStep {
                            biometric_verified,
                            draft,
                            open: bio_open,
                        }
                    }
                }

                CompleteSetupButton {
                    can_continue: can_continue(),
                    submitting,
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
fn TermsStep(terms: bool, draft: Signal<OnboardingDraft>, open: bool) -> Element {
    rsx! {
        StepCollapse {
            title: "Terms of Service & Privacy Policy",
            open,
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
                        class: "checkbox",
                        required: true,
                        checked: terms,
                        oninput: move |ev| {
                            draft.write().terms = ev.checked();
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
    dob_confirmed: bool,
    dob_error: Option<&'static str>,
    dob_confirmation_disabled: bool,
    draft: Signal<OnboardingDraft>,
    open: bool,
) -> Element {
    rsx! {
        StepCollapse {
            title: "Date of Birth",
            open,
            completed: dob_confirmed,
            label { class: "input validator w-full",
                input {
                    r#type: "date",
                    required: true,
                    value: "{draft.read().dob}",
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
                        class: "checkbox",
                        required: true,
                        checked: dob_confirmed,
                        disabled: dob_confirmation_disabled,
                        oninput: move |ev| {
                            draft.write().dob_confirmed = ev.checked();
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
    is_pin_valid: bool,
    is_bio_available: bool,
    draft: Signal<OnboardingDraft>,
    open: bool,
) -> Element {
    rsx! {
        StepCollapse {
            title: "Security PIN",
            open,
            completed: is_pin_valid,
            div { class: "space-y-2",
                p {
                    "Create a PIN (6+ digits) for secure access. This is required even if you use biometrics."
                }
                label { class: "input validator w-full",
                    input {
                        r#type: "password",
                        inputmode: "numeric",
                        placeholder: "PIN",
                        required: true,
                        pattern: "[0-9]{{6,}}",
                        value: "{draft.read().pin}",
                        oninput: move |ev| {
                            draft.write().pin = ev.value();
                        },
                    }
                }
                p { class: "validator-hint", "6 or more digits" }
            }
        }
    }
}

#[component]
fn BiometricsStep(biometric_verified: bool, draft: Signal<OnboardingDraft>, open: bool) -> Element {
    rsx! {
        StepCollapse {
            title: "Biometric Identity",
            open,
            completed: biometric_verified,
            div { class: "flex items-center gap-4",
                div { class: "list-col-grow",
                    p {
                        "Your device supports secure biometrics. Please verify to enable secure access."
                    }
                    if biometric_verified {
                        p { class: "text-success mt-1", "Identity Verified ✓" }
                    }
                }
                button {
                    class: "btn btn-secondary btn-circle",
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
    draft: Signal<OnboardingDraft>,
    mut save_error: Signal<Option<String>>,
) -> Element {
    let nav = use_navigator();

    rsx! {
        button {
            class: "btn btn-secondary w-full mt-6",
            disabled: !can_continue || submitting(),
            onclick: move |_| {
                async move {
                    submitting.set(true);
                    let (name, dob_val, pin_val, terms, bio) = {
                        let d = draft.read();
                        let name = USER.read().as_ref().map(|u| u.username().to_owned()).unwrap_or_default();
                        (
                            name,
                            input_to_yyyymmdd(&d.dob).unwrap_or_default(),
                            d.pin.clone(),
                            d.terms,
                            d.biometric_verified,
                        )
                    };
                    let existing_keypair = USER.read().as_ref().and_then(|u| u.runtime.keypair.clone());

                    match user::update_onboarding(&name, dob_val, &pin_val, terms, bio).await {
                        Ok(mut updated) => {
                            if updated.runtime.keypair.is_none() {
                                updated.runtime.keypair = existing_keypair;
                            }
                            let needs = updated.needs_onboarding();
                            USER.with_mut(|state| *state = Some(updated));
                            if !needs {
                                nav.replace(Route::default());
                            }
                            save_error.set(None);
                        }
                        Err(e) => {
                            report_nonfatal(
                                "components.post_register",
                                "Failed to complete onboarding",
                                format!("{name}: {e}"),
                            );
                            save_error.set(Some(
                                "Unable to complete setup right now. Please try again.".to_string(),
                            ));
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
fn StepCollapse(title: &'static str, open: bool, completed: bool, children: Element) -> Element {
    rsx! {
        details {
            class: "collapse collapse-arrow join-item border-b border-base-content/5",
            "name": "onboarding",
            open,
            summary { class: "collapse-title",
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
    drop(route);
    rsx! {
        PostRegister {}
    }
}
