//! User profile settings page.
//! Minimal UI focusing on personal information.

use crate::{
    USER,
    helpers::{spawn, sync::background_errors::report_nonfatal},
    router::Route,
    user,
    user::validation::{input_to_yyyymmdd, yyyymmdd_to_input},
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

    let dob_valid = use_memo(move || input_to_yyyymmdd(&dob.read()).is_some());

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
                        div { "{username}" }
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
                            p { class: "validator-hint", "Required" }
                        }

                        div { class: "w-full",
                            label { class: "label cursor-pointer gap-4 mt-3 validator",
                                input {
                                    r#type: "checkbox",
                                    class: "checkbox checkbox-xs",
                                    required: true,
                                    checked: confirmed,
                                    disabled: !dob_valid(),
                                    oninput: move |ev| {
                                        let checked = ev.checked();
                                        confirmed.set(checked);
                                        if !checked {
                                            return;
                                        }
                                        let Some(dob_value) = input_to_yyyymmdd(&dob.read()) else {
                                            confirmed.set(false);
                                            return;
                                        };

                                        USER.with_mut(|u| {
                                            if let Some(u) = u.as_mut() {
                                                u.set_dob(dob_value);
                                            }
                                        });
                                        nav.replace(Route::Account);

                                        let uname = username.clone();
                                        spawn(async move {
                                            if let Err(e) = user::update_dob(&uname, dob_value).await {
                                                report_nonfatal(
                                                    "settings.profile",
                                                    "Failed to persist DOB update",
                                                    format!("{uname}: {e}"),
                                                );
                                            }
                                        });
                                    },
                                }
                                "I confirm this is my true date of birth"
                            }
                            p { class: "validator-hint", "Please confirm" }
                        }
                    }
                }
            }
        }
    }
}
