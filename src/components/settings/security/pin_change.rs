use crate::{
    components::shared::{FeedbackKind, FormFeedback, render_validated_pin, use_form_field_manual},
    helpers::{async_utils::sleep_ms, spawn},
    session,
    user::{self, password::PinVerifyResult, validation::validate_pin},
};
use dioxus::{logger::tracing::warn, prelude::*};

fn confirm_pin_error(confirm: &str, next: &str) -> Option<&'static str> {
    if confirm.is_empty() || confirm == next {
        None
    } else {
        Some("PINs do not match")
    }
}

#[component]
pub(super) fn PinChange(username: ReadSignal<String>, bio_enabled: Memo<bool>) -> Element {
    let mut cur_pin = use_form_field_manual("", true, |v| {
        if validate_pin(v) { None } else { Some("6 or more digits") }
    });
    let mut next_pin = use_form_field_manual("", true, |v| {
        if validate_pin(v) { None } else { Some("6 or more digits") }
    });
    let mut confirm = use_form_field_manual("", true, {
        let next_value = next_pin.value;
        move |v| {
            let next = next_value.read();
            confirm_pin_error(v, next.as_str())
        }
    });
    let mut feedback = use_signal(|| None::<(FeedbackKind, String)>);
    let mut last_auth_attempt = use_signal(|| None::<(String, String)>);

    let can_submit = use_memo(move || {
        (cur_pin.is_valid)() && (next_pin.is_valid)() && (confirm.is_valid)()
    });

    use_effect(move || {
        if !can_submit() {
            return;
        }
        let cur = (cur_pin.value)();
        let next = (next_pin.value)();
        let pair = (cur.clone(), next.clone());
        if last_auth_attempt() == Some(pair.clone()) {
            return;
        }
        last_auth_attempt.set(Some(pair));
        let name = username();
        let bio = bio_enabled();
        spawn(async move {
            match user::verify_pin(&name, &cur).await {
                Ok(PinVerifyResult::Verified) => {}
                Ok(PinVerifyResult::Incorrect { .. }) => {
                    feedback.set(Some((FeedbackKind::Error, "Current PIN is incorrect".into())));
                    return;
                }
                Ok(PinVerifyResult::Cooldown { .. }) => {
                    feedback.set(Some((
                        FeedbackKind::Error,
                        "Too many attempts. Wait for the PIN cooldown to expire.".into(),
                    )));
                    return;
                }
                Err(e) => {
                    warn!("Failed to verify current PIN for {name}: {e:#}");
                    last_auth_attempt.set(None);
                    feedback.set(Some((
                        FeedbackKind::Error,
                        "Unable to verify the current PIN right now. Please try again.".into(),
                    )));
                    return;
                }
            }
            if let Ok(updated) = user::update_security(&name, Some(&next), bio).await {
                    session::phase::mutate_authenticated_user(|u| {
                        u.set_pin_hash(updated.pin_hash());
                        u.set_biometrics_enabled(updated.biometrics_enabled());
                    });
                    cur_pin.value.set(String::new());
                    cur_pin.is_dirty.set(false);
                    next_pin.value.set(String::new());
                    next_pin.is_dirty.set(false);
                    confirm.value.set(String::new());
                    confirm.is_dirty.set(false);
                    last_auth_attempt.set(None);
                    feedback.set(Some((FeedbackKind::Success, "PIN updated".into())));
                    let mut fb = feedback;
                    spawn(async move {
                        sleep_ms(3000).await;
                        if fb().is_some_and(|(k, _)| matches!(k, FeedbackKind::Success)) {
                            fb.set(None);
                        }
                    });
                } else {
                    last_auth_attempt.set(None);
                    feedback.set(Some((
                        FeedbackKind::Error,
                        "Failed to update PIN. Please try again.".into(),
                    )));
                }
        });
    });

    rsx! {
        ul { class: "list bg-base-200 rounded-box shadow-md [font-size:0.75rem]",
            li { class: "p-4 pb-0", "Device PIN" }
            li { class: "list-row",
                fieldset { class: "fieldset list-col-grow gap-2",
                    {render_validated_pin(&cur_pin, "Current PIN", Some("6 or more digits"), 6)}
                    {render_validated_pin(&next_pin, "New PIN", Some("6 or more digits"), 6)}
                    {render_validated_pin(&confirm, "Confirm PIN", Some("6 or more digits"), 6)}
                }
            }
            if let Some((kind, message)) = feedback() {
                li { class: "px-4 pb-4 pt-1",
                    FormFeedback { kind, message, compact: true }
                }
            }
        }
    }
}
