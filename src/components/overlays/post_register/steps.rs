//! Individual step components for the post-registration onboarding wizard.

use super::OnboardingDraft;
use crate::user::crypto::biometric;
use dioxus::prelude::*;

#[component]
pub(super) fn TermsStep(terms: bool, draft: Signal<OnboardingDraft>, open: bool) -> Element {
    rsx! {
        StepCollapse {
            title: "Terms of Service & Privacy Policy",
            open,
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
                        class: "checkbox checkbox-xs",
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
pub(super) fn DobStep(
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
            label { class: "input input-sm validator w-full",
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
                p { class: "validator-hint", "Date of birth (must be at least 13 years old)" }
            }
            div {
                label { class: "label cursor-pointer gap-4 mt-3 validator",
                    input {
                        r#type: "checkbox",
                        class: "checkbox checkbox-xs",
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
pub(super) fn PinStep(
    is_pin_valid: bool,
    is_bio_available: bool,
    draft: Signal<OnboardingDraft>,
    open: bool,
) -> Element {
    rsx! {
        StepCollapse {
            title: "Security PIN",
            open,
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
pub(super) fn BiometricsStep(
    biometric_verified: bool,
    draft: Signal<OnboardingDraft>,
    open: bool,
) -> Element {
    rsx! {
        StepCollapse {
            title: "Biometric Identity",
            open,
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
                    class: "btn btn-sm btn-secondary btn-circle",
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
pub(super) fn StepCollapse(title: &'static str, open: bool, children: Element) -> Element {
    rsx! {
        details {
            class: "collapse collapse-arrow join-item border-b border-base-content/5",
            "name": "onboarding",
            open,
            summary { class: "collapse-title text-sm font-medium", "{title}" }
            div { class: "collapse-content space-y-2 pb-2", {children} }
        }
    }
}
