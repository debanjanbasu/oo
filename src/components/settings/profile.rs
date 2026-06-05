//! User profile settings page.
//! Minimal UI focusing on personal information.

use crate::{
    USER,
    helpers::spawn,
    router::Route,
    storage::background_errors::report_nonfatal,
    user,
    user::validation::{input_to_yyyymmdd, validate_dob, yyyymmdd_to_input},
};
use dioxus::prelude::*;

#[component]
pub fn Profile() -> Element {
    let nav = use_navigator();
    let (username, dob_yyyymmdd) = {
        let user_guard = USER.read();
        let Some(ref user) = *user_guard else {
            return rsx! { "No user found" };
        };
        (user.username().to_string(), user.dob_yyyymmdd())
    };

    let mut dob = use_signal(|| yyyymmdd_to_input(dob_yyyymmdd));
    let mut confirmed = use_signal(|| dob_yyyymmdd != 0);
    let mut saving = use_signal(|| false);
    let mut save_error = use_signal(|| None::<String>);

    let dob_error = use_memo(move || {
        let value = dob.read();
        if value.is_empty() {
            return None;
        }
        input_to_yyyymmdd(&value).map_or(Some("Date of birth is required"), validate_dob)
    });
    let dob_valid =
        use_memo(move || dob_error().is_none() && input_to_yyyymmdd(&dob.read()).is_some());

    rsx! {
        div { class: "mx-auto max-w-sm p-4 pb-20 space-y-6",
            ul { class: "list bg-base-200 rounded-box shadow-md [font-size:0.75rem]",
                li { class: "list-row",
                    span { class: "icon-[line-md--account]", "aria-hidden": "true" }
                    div { "Profile Information" }
                }
            }

            // ── Username (Read-only) ──
            ul { class: "list bg-base-200 rounded-box shadow-md [font-size:0.75rem]",
                li { class: "list-row",
                    div { class: "list-col-grow",
                        div { "Username" }
                        div { "{username.to_string()}" }
                    }
                }
            }

            // ── Date of Birth ──
            ul { class: "list bg-base-200 rounded-box shadow-md [font-size:0.75rem]",
                li { class: "list-row",
                    fieldset { class: "fieldset list-col-grow",
                        legend { class: "fieldset-legend", "Date of Birth" }
                        div { class: "w-full",
                            label { class: "input input-sm validator w-full",
                                input {
                                    r#type: "date",
                                    required: true,
                                    value: dob,
                                    oninput: move |ev| {
                                        dob.set(ev.value());
                                        confirmed.set(false);
                                    },
                                }
                            }
                            if let Some(err) = dob_error() {
                                p { class: "text-error mt-1", "{err.to_string()}" }
                            } else {
                                p { class: "validator-hint", "Date of birth (must be at least 13 years old)" }
                            }
                        }

                        div { class: "w-full",
                            label { class: "label cursor-pointer gap-4 mt-3 validator",
                                input {
                                    r#type: "checkbox",
                                    class: "checkbox checkbox-xs",
                                    required: true,
                                    checked: confirmed,
                                    disabled: !dob_valid() || saving(),
                                    oninput: move |ev| {
                                        let checked = ev.checked();
                                        confirmed.set(checked);
                                        if !checked || saving() {
                                            return;
                                        }
                                        let Some(dob_value) = input_to_yyyymmdd(&dob.read()) else {
                                            confirmed.set(false);
                                            return;
                                        };

                                        save_error.set(None);
                                        saving.set(true);

                                        let uname = username.clone();
                                        spawn(async move {
                                            match user::update_dob(&uname, dob_value).await {
                                                Ok(()) => {
                                                    crate::session::phase::mutate_authenticated_user(|u| {
                                                        u.set_dob(dob_value);
                                                    });
                                                    saving.set(false);
                                                    nav.replace(Route::Account);
                                                }
                                                Err(e) => {
                                                    confirmed.set(false);
                                                    saving.set(false);
                                                    save_error.set(Some(format!("Failed to save: {e}")));
                                                    report_nonfatal(
                                                        "settings.profile",
                                                        "Failed to persist DOB update",
                                                        format!("{uname}: {e}"),
                                                    );
                                                }
                                            }
                                        });
                                    },
                                }
                                "I confirm this is my true date of birth"
                            }
                            p { class: "validator-hint", "Please confirm" }
                            if let Some(ref err) = *save_error.read() {
                                p { class: "text-error mt-1", "{err.to_string()}" }
                            }
                        }
                    }
                }
            }
        }
    }
}
