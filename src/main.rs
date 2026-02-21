mod components;
mod helpers;
mod models;
mod router;
mod veilid;

use crate::{
    components::ErrorToast,
    models::user::User,
    router::{GateRoute, Route},
    veilid::veilid_core::{get_veilid_api, veilid_shutdown},
};
use dioxus::{core::use_drop, logger::tracing::Level, prelude::*};

const FAVICON: Asset = asset!("/assets/favicon.ico");
const TAILWIND_CSS: Asset = asset!("/assets/tailwind.css");
const FONT_COLLECTION: Asset = asset!("/assets/fonts/3270-Regular.woff2");

static USER: GlobalSignal<Option<User>> = Signal::global(|| None);

fn main() {
    let _ = dioxus::logger::init(Level::INFO);
    dioxus::launch(App);
}

#[component]
fn App() -> Element {
    // Initialize Veilid API once at mount, then try to hydrate a remembered user.
    use_hook(|| {
        spawn(async {
            let _ = get_veilid_api().await;
            if let Ok(Some(user)) = crate::models::user::hydrate_remembered_user().await {
                USER.with_mut(|state| *state = Some(user));
            }
        });
    });

    use_drop(|| {
        spawn(async { let _ = veilid_shutdown().await; });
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
            if matches!(USER(), Some(ref user) if !user.needs_onboarding()) {
                Router::<Route> {}
            } else {
                Router::<GateRoute> {}
            }
        }
    }
}
