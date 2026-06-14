use crate::{
    components::PinGate,
    platform::deep_link,
    router::{AuthRoute, OnboardingRoute, Route, helpers::route_update_config},
    session::phase::{SESSION, SessionPhase},
};
use dioxus::prelude::*;
use dioxus_router::RouterConfig;

#[component]
pub fn ActiveRouter() -> Element {
    let refresh_signal = deep_link::use_runtime_refresh_signal();
    let mut auth_router_key = use_signal(|| 0_u64);

    use_effect(move || {
        let refresh = refresh_signal();
        if deep_link::pending_route() == Some(deep_link::DeepLinkRoute::Pairing)
            && *auth_router_key.peek() != refresh
        {
            auth_router_key.set(refresh);
        }
    });

    let phase = SESSION.read();
    match &*phase {
        SessionPhase::PendingBiometric(_) => rsx! { div {} },
        SessionPhase::PendingSecondFactor(_) => rsx! { PinGate {} },
        SessionPhase::Authenticated(user) if user.needs_onboarding() => rsx! {
            Router::<OnboardingRoute> {}
        },
        SessionPhase::Authenticated(_) => rsx! {
            Router::<Route> { config: route_update_config() }
        },
        SessionPhase::Anonymous => rsx! {
            Router::<AuthRoute> {
                key: "{auth_router_key()}",
                config: |()| {
                    RouterConfig::default().on_update(|state| {
                        // Auto-route to /pair when a pair deep link is pending.
                        // The router key is refreshed when a new runtime pair link
                        // arrives so this redirect also applies beyond initial mount.
                        if deep_link::pending_route() == Some(deep_link::DeepLinkRoute::Pairing)
                            && state.current() != AuthRoute::Pairing
                        {
                            return NavigationTarget::Internal(AuthRoute::Pairing).into();
                        }
                        None
                    })
                }
            }
        },
    }
}
