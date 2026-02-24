//! Profile page — view and edit personal details.

use crate::{
    helpers::post_register::{input_to_yyyymmdd, yyyymmdd_to_input},
    models::user,
    router::Route,
    USER,
};
use dioxus::prelude::*;

/// Profile: DOB (editable), DHT key (read-only).
#[component]
pub fn Profile() -> Element {
    let user_guard = USER.read();
    let Some(user) = user_guard.as_ref() else {
        return rsx! {};
    };
    let mut dob = use_signal(|| yyyymmdd_to_input(user.dob_yyyymmdd()));
    let username = user.username().to_string();
    let dht_key = user.dht_key().to_string();
    drop(user_guard);

    let dob_valid = use_memo(move || input_to_yyyymmdd(&dob.read()).is_some());
    let mut confirmed = use_signal(|| false);
    let nav = use_navigator();

    rsx! {
        div { class: "mx-auto max-w-lg p-4 pb-20 space-y-6",
            // ── Header ──
            ul { class: "list bg-base-100 rounded-box shadow-md",
                li { class: "list-row",
                    span { class: "icon-[line-md--person-twotone]", "aria-hidden": "true" }
                    div { "Profile" }
                }
            }

            // ── Date of Birth ──
            ul { class: "list bg-base-100 rounded-box shadow-md",
                li { class: "list-row",
                    fieldset { class: "fieldset list-col-grow",
                        legend { class: "fieldset-legend text-xs", "Date of Birth" }
                        label { class: "input validator w-full",
                            input {
                                r#type: "date",
                                required: true,
                                value: dob,
                                oninput: move |ev| {
                                    dob.set(ev.value());
                                    confirmed.set(false);
                                },
                            }
                            p { class: "validator-hint", "Required" }
                        }

                        label { class: "label cursor-pointer gap-4 mt-3 validator",
                            input {
                                r#type: "checkbox",
                                class: "checkbox checkbox-primary",
                                required: true,
                                checked: confirmed,
                                disabled: !dob_valid(),
                                oninput: move |ev| {
                                    let checked = ev.checked();
                                    confirmed.set(checked);
                                    let uname = username.clone();
                                    async move {
                                        if checked {
                                            let dob_value =
                                                input_to_yyyymmdd(&dob.read()).unwrap_or_default();
                                            user::update_dob(&uname, dob_value).await?;
                                            USER.with_mut(|u| {
                                                if let Some(u) = u.as_mut() {
                                                    u.set_dob(dob_value);
                                                }
                                            });
                                            nav.replace(Route::Account);
                                        }
                                        Ok(())
                                    }
                                },
                            }
                            "I confirm this is my true date of birth"
                            p { class: "validator-hint", "Please confirm" }
                        }
                    }
                }
            }

            // ── DHT Key (read-only, shown only if populated) ──
            if !dht_key.is_empty() {
                ul { class: "list bg-base-100 rounded-box shadow-md",
                    li { class: "list-row",
                        fieldset { class: "fieldset list-col-grow",
                            legend { class: "fieldset-legend text-xs", "DHT Key" }
                            input {
                                r#type: "text",
                                class: "input w-full font-mono text-xs",
                                value: "{dht_key}",
                                readonly: true,
                            }
                        }
                    }
                }
            }
        }
    }
}
