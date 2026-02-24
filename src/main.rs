//! Application entry point. Boots the Dioxus runtime, hydrates user state from
//! Veilid's table store, and selects the appropriate router (auth / onboarding / main).

mod components;
mod helpers;
mod models;
mod router;
mod veilid;
use crate::{
    components::{ErrorToast, PinGate},
    helpers::biometric,
    models::{app_state::AppState, user::User},
    router::nav_item::NAV_ITEMS,
    router::{AuthRoute, OnboardingRoute, Route},
    veilid::veilid_core::{get_veilid_api, veilid_shutdown},
};
use dioxus::{core::use_drop, logger::tracing::Level, prelude::*};

const FAVICON: Asset = asset!("/assets/favicon.ico");
const TAILWIND_CSS: Asset = asset!("/assets/tailwind.css");
const FONT_COLLECTION: Asset = asset!("/assets/fonts/3270-Regular.woff2");

/// The currently authenticated user, or `None` if no session is active.
static USER: GlobalSignal<Option<User>> = Signal::global(|| None);
/// Persisted UI state (nav bar order, last active route) for the logged-in user.
static APP_STATE: GlobalSignal<AppState> = Signal::global(AppState::default);
/// User authenticated by credentials but awaiting PIN verification.
static PENDING_USER: GlobalSignal<Option<User>> = Signal::global(|| None);

fn main() {
    let _ = dioxus::logger::init(Level::INFO);
    dioxus::launch(App);
}

/// Attempts biometric verification if enabled and available.
/// Returns `true` (user verified) or `false` (needs PIN gate).
/// Users without a PIN or still onboarding skip second-factor entirely.
fn try_biometric(user: &User) -> bool {
    if user.pin().is_empty() || user.needs_onboarding() {
        return true;
    }
    user.biometrics_enabled()
        && biometric::can_check()
        && biometric::authenticate_user("Verify your identity")
}

/// Routes a credential-verified user through second-factor (biometric or PIN gate).
fn admit_user(user: User) {
    if try_biometric(&user) {
        USER.with_mut(|state| *state = Some(user));
    } else {
        PENDING_USER.with_mut(|p| *p = Some(user));
    }
}

#[component]
fn App() -> Element {
    // Auto-login: start Veilid, try to decrypt a remembered user's keypair,
    // and hydrate persisted UI state before rendering any router.
    let hydration = use_resource(|| async {
        let _ = get_veilid_api().await;
        let Some(user) = crate::models::user::hydrate_remembered_user()
            .await
            .ok()
            .flatten()
        else {
            return;
        };
        admit_user(user);
    });

    // Reactive: hydrate APP_STATE whenever USER changes (covers auto-login,
    // manual login, and post-registration paths).
    use_resource(move || async move {
        if let Some(ref user) = *USER.read() {
            let username = user.username().to_string();
            if let Ok(state) = AppState::hydrate(&username, &NAV_ITEMS).await {
                *APP_STATE.write() = state;
            }
        }
    });

    use_drop(|| {
        spawn(async {
            let _ = veilid_shutdown().await;
        });
    });

    rsx! {
        meta {
            name: "viewport",
            content: "width=device-width, initial-scale=1.0, maximum-scale=1.0, user-scalable=no, shrink-to-fit=no, viewport-fit=cover",
        }
        document::Link { rel: "icon", href: FAVICON }
        document::Stylesheet { href: TAILWIND_CSS }
        document::Link {
            rel: "preload",
            href: FONT_COLLECTION,
            r#as: "font",
            r#type: "font/woff2",
            crossorigin: "anonymous",
        }
        document::Style {
            r"
            @font-face {{
                font-family: 'IBM3270';
                font-style: normal;
                font-weight: 400;
                font-display: swap;
                src: url('{FONT_COLLECTION}') format('woff2');
            }}
            "
        }
        ErrorBoundary {
            handle_error: move |error: ErrorContext| rsx! {
                ErrorToast { error }
            },
            if hydration.read().is_some() {
                if PENDING_USER.read().is_some() {
                    PinGate {}
                } else if let Some(ref user) = *USER.read() {
                    if user.needs_onboarding() {
                        Router::<OnboardingRoute> {}
                    } else {
                        Router::<Route> {}
                    }
                } else {
                    Router::<AuthRoute> {}
                }
            }
        }
    }
}
