//! Password change sub-component for the security settings page.

use crate::{
    components::shared::{
        FeedbackKind, FormFeedback, render_validated_password, use_form_field_manual,
    },
    helpers::{async_utils::sleep_ms, spawn},
    storage::background_errors::report_nonfatal,
    user::{self, password::PasswordChangeError, validation::validate_password},
};
use dioxus::prelude::*;

fn confirm_password_error(confirm: &str, next: &str) -> Option<&'static str> {
    if confirm.is_empty() || confirm == next {
        None
    } else {
        Some("Passwords do not match")
    }
}

#[component]
pub(super) fn PasswordChange(username: ReadSignal<String>) -> Element {
    let mut cur = use_form_field_manual("", true, |v: &str| {
        if v.is_empty() { Some("Required") } else { None }
    });
    let mut next = use_form_field_manual("", true, |v| {
        if validate_password(v) {
            None
        } else {
            Some("8–256 characters with uppercase, lowercase, number, and special character")
        }
    });
    let mut confirm = use_form_field_manual("", true, {
        let next_value = next.value;
        move |v| {
            let next_password = next_value.read();
            confirm_password_error(v, next_password.as_str())
        }
    });
    let mut feedback = use_signal(|| None::<(FeedbackKind, String)>);
    let mut last_auth_attempt = use_signal(|| None::<(String, String)>);

    let can_submit = use_memo(move || {
        (cur.is_valid)() && (next.is_valid)() && (confirm.is_valid)()
    });

    use_effect(move || {
        if !can_submit() {
            return;
        }
        let cur_val = (cur.value)();
        let next_val = (next.value)();
        let pair = (cur_val.clone(), next_val.clone());
        if last_auth_attempt() == Some(pair.clone()) {
            return;
        }
        last_auth_attempt.set(Some(pair));
        let name = username();
        spawn(async move {
            match user::change_password(&name, &cur_val, &next_val).await {
                Ok(()) => {
                    cur.value.set(String::new());
                    cur.is_dirty.set(false);
                    next.value.set(String::new());
                    next.is_dirty.set(false);
                    confirm.value.set(String::new());
                    confirm.is_dirty.set(false);
                    last_auth_attempt.set(None);
                    feedback.set(Some((FeedbackKind::Success, "Password updated".into())));
                    let mut fb = feedback;
                    spawn(async move {
                        sleep_ms(3000).await;
                        if fb().is_some_and(|(k, _)| matches!(k, FeedbackKind::Success)) {
                            fb.set(None);
                        }
                    });
                }
                Err(PasswordChangeError::IncorrectPassword) => {
                    feedback.set(Some((
                        FeedbackKind::Error,
                        "Incorrect current password".into(),
                    )));
                }
                Err(PasswordChangeError::InvalidNewPassword) => {
                    feedback.set(Some((
                        FeedbackKind::Error,
                        "Use 8–256 characters with uppercase, lowercase, number, and special character"
                            .into(),
                    )));
                }
                Err(e) => {
                    report_nonfatal(
                        "settings.password_change",
                        "Password update failed",
                        format!("{name}: {e}"),
                    );
                    last_auth_attempt.set(None);
                    feedback.set(Some((
                        FeedbackKind::Error,
                        "Unable to update password right now. Please try again.".into(),
                    )));
                }
            }
        });
    });

    rsx! {
        ul { class: "list bg-base-200 rounded-box shadow-md text-[0.75rem]",
            li { class: "p-4 pb-0", "Account Password" }
            li { class: "list-row",
                fieldset { class: "fieldset list-col-grow gap-2",
                    {render_validated_password(
                        &cur,
                        "Current Password",
                        Some("Required"),
                        None,
                        Some("current-password"),
                    )}
                    {render_validated_password(
                        &next,
                        "New Password",
                        Some("8–256 characters with uppercase, lowercase, number, and special character"),
                        None,
                        Some("new-password"),
                    )}
                    {render_validated_password(
                        &confirm,
                        "Confirm Password",
                        None,
                        None,
                        Some("new-password"),
                    )}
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
