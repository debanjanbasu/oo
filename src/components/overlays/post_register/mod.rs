//! Post-registration onboarding wizard.
//! Consolidates form state into a single signal for simplicity and performance.

mod steps;

use crate::{
    USER,
    components::shared::CenteredPage,
    helpers::spawn,
    storage::background_errors::report_nonfatal,
    user,
    user::validation::{input_to_yyyymmdd, validate_dob, validate_pin, yyyymmdd_to_input},
};
use dioxus::prelude::*;

use steps::{BiometricsStep, DobStep, PinStep, TermsStep};

/// Accumulated form state for the four-step onboarding wizard.
pub(super) struct OnboardingDraft {
    pub dob: String,
    pub dob_confirmed: bool,
    pub pin: String,
    pub terms: bool,
    pub biometric_verified: bool,
}

#[component]
pub fn PostRegister() -> Element {
    let is_bio_available = user::biometric::can_check();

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

    let mut draft = use_signal(|| OnboardingDraft {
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
    let mut attempted_bio_prompt = use_signal(|| false);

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

    use_effect(move || {
        let should_prompt = {
            let d = draft.read();
            d.terms
                && d.dob_confirmed
                && (has_existing_pin || validate_pin(&d.pin))
                && is_bio_available
                && !d.biometric_verified
        };

        if cfg!(target_arch = "wasm32") || !should_prompt || attempted_bio_prompt() {
            return;
        }

        attempted_bio_prompt.set(true);
        spawn(async move {
            if user::biometric::authenticate_async("Verify Identity").await {
                draft.write().biometric_verified = true;
            }
        });
    });

    rsx! {
        CenteredPage {
            div {
                class: "w-full max-w-sm",
                p { class: "text-base-content/60 text-center mb-4 text-sm",
                    "Welcome, "
                    strong { class: "text-base-content", "{username.to_string()}" }
                }

                div {
                    class: "join join-vertical rounded-box shadow-md bg-base-200 w-full",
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
                    p { class: "text-error text-center mt-2", "{err.to_string()}" }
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
    rsx! {
        button {
            class: "btn btn-sm btn-secondary w-full mt-6",
            id: "onboarding-complete-button",
            "aria-label": "Complete setup",
            disabled: !can_continue || submitting(),
            onclick: move |_| {
                async move {
                    if submitting() {
                        return;
                    }
                    submitting.set(true);
                    // C-S6: read USER once before draft.read() to avoid nested signal reads.
                    let (name, existing_keypair) = {
                        let user_guard = USER.read();
                        let u_opt = user_guard.as_ref();
                        let n = u_opt.map(|u| u.username().to_owned()).unwrap_or_default();
                        let kp = u_opt.and_then(|u| u.runtime.keypair.clone());
                        (n, kp)
                    };
                    let (dob_val, pin_val, terms, bio) = {
                        let d = draft.read();
                        (
                            input_to_yyyymmdd(&d.dob).unwrap_or_default(),
                            d.pin.clone(),
                            d.terms,
                            d.biometric_verified,
                        )
                    };

                    let pin_opt = if pin_val.is_empty() { None } else { Some(pin_val.as_str()) };
                    match user::update_onboarding(&name, dob_val, pin_opt, terms, bio).await {
                        Ok(mut updated) => {
                            if updated.runtime.keypair.is_none() {
                                updated.runtime.keypair = existing_keypair;
                            }
                            crate::session::phase::mutate_authenticated_user(|u| {
                                *u = updated;
                            });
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

/// Catch-all route handler: renders `PostRegister` for any unrecognised path.
#[component]
pub fn PostRegisterCatchAll(route: Vec<String>) -> Element {
    drop(route);
    rsx! {
        PostRegister {}
    }
}
