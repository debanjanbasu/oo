//! Application entry point. Boots the Dioxus runtime, hydrates user state from
//! Veilid's table store, and selects the appropriate router (auth / onboarding / main).

mod components;
mod helpers;
mod models;
mod router;
mod veilid;
use crate::{
    components::{ErrorToast, PinGate},
    helpers::auth::admit_user,
    models::{app_state::AppState, user, user::User},
    router::nav_item::NAV_ITEMS,
    router::{AuthRoute, OnboardingRoute, Route},
    veilid::veilid_core::{get_veilid_api, veilid_shutdown},
};
use dioxus::{core::use_drop, logger, logger::tracing::Level, prelude::*};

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
    let _ = logger::init(Level::INFO);
    #[cfg(any(feature = "desktop", feature = "mobile"))]
    {
        #[cfg(feature = "desktop")]
        use dioxus::desktop::Config;
        #[cfg(all(feature = "mobile", not(feature = "desktop")))]
        use dioxus::mobile::Config;
        dioxus::LaunchBuilder::new()
            .with_cfg(
                Config::new().with_custom_head(r#"<meta name="viewport" content="width=device-width, initial-scale=1.0, maximum-scale=1.0, user-scalable=no, viewport-fit=cover"><style>html{padding-top:env(safe-area-inset-top)}</style>"#.into()),
            )
            .launch(App);
    }
    #[cfg(not(any(feature = "desktop", feature = "mobile")))]
    dioxus::launch(App);
}

#[component]
fn App() -> Element {
    // Auto-login: start Veilid, try to decrypt a remembered user's keypair,
    // and hydrate persisted UI state before rendering any router.
    let hydration = use_resource(|| async {
        get_veilid_api().await.map_err(|e| anyhow::anyhow!("{e}"))?;
        if let Some(user) = user::hydrate_remembered_user().await? {
            admit_user(user).await;
        }
        anyhow::Ok(())
    });

    // Reactive: hydrate APP_STATE whenever USER changes (covers auto-login,
    // manual login, and post-registration paths).
    use_resource(move || async move {
        if let Some(ref user) = *USER.read() {
            let username = user.username().to_string();
            let state = AppState::hydrate(&username, &NAV_ITEMS).await?;
            *APP_STATE.write() = state;
        }
        anyhow::Ok(())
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
            match hydration.read().as_ref() {
                None => rsx! {},
                Some(Err(err)) => {
                    let msg = err.to_string();
                    rsx! {
                        div { class: "grid min-h-dvh place-items-center p-4",
                            div { class: "alert alert-error max-w-md shadow-lg",
                                span { class: "icon-[line-md--alert-circle-twotone-loop] text-2xl", "aria-hidden": "true" }
                                span { "{msg}" }
                            }
                        }
                    }
                }
                Some(Ok(())) => {
                    if PENDING_USER.read().is_some() {
                        rsx! { PinGate {} }
                    } else if let Some(ref user) = *USER.read() {
                        if user.needs_onboarding() {
                            rsx! { Router::<OnboardingRoute> {} }
                        } else {
                            rsx! { Router::<Route> {} }
                        }
                    } else {
                        rsx! { Router::<AuthRoute> {} }
                    }
                }
            }
        }
    }
}
