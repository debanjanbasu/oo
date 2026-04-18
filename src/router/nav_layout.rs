// NOTE: This file is intentionally kept as a single module (~333 LOC) because
// NavItem, DockSection, and NavLayout share tightly coupled drag-and-drop state
// (dragging, is_dragging, dock_rect signals) and helper functions (displace_item,
// split_nav_items) that would require awkward cross-file signal threading if split.

//! Main app navigation layout with a bottom dock, drag-and-drop reorder,
//! and a hidden-checkbox popup for overflow items.

use crate::{
    LAST_ACTIVE_ROUTE, NAV_BAR_ITEMS,
    chat::{
        chat_helpers::{ChatInputError, add_contact},
        invite::PENDING_INVITES,
    },
    components::overlays::deep_link_toast::{DeepLinkToast, show_deep_link_toast},
    components::{ErrorToast, report_overlay_error},
    helpers::spawn,
    platform::{deep_link, share_urls},
    router::{
        Route,
        helpers::persist_nav_order,
        nav_item::{NavItemData, NavItemId},
    },
    storage::background_errors::report_nonfatal,
};

use dioxus::prelude::*;

/// Maximum number of items shown directly in the dock; extras go into a "More" popup.
const DOCK_ITEMS_COUNT: usize = 4;

/// Minimum px of finger movement before a touch becomes a drag.
const DRAG_THRESHOLD: f64 = 10.0;

/// Cached bounding rect for the dock element (touch hit-testing).
#[derive(Clone, Copy, PartialEq)]
struct DockRect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

/// Splits nav items into dock-visible and overflow groups.
const fn split_nav_items(nav_bar_items: &[NavItemData]) -> (&[NavItemData], &[NavItemData]) {
    if nav_bar_items.len() > DOCK_ITEMS_COUNT {
        nav_bar_items.split_at(DOCK_ITEMS_COUNT)
    } else {
        (nav_bar_items, &[])
    }
}

/// Moves item at `from_id` to the position of `to_id`, shifting others.
///
/// Uses `peek()` first to avoid opening a write guard (and the rerender it
/// triggers on drop) when no mutation is actually needed.
fn displace_item(from_id: NavItemId, to_id: NavItemId) {
    if from_id == to_id {
        return;
    }
    // Single write guard — compute positions and mutate atomically to avoid TOCTOU.
    let mut items = NAV_BAR_ITEMS.write();
    let Some(from) = items.iter().position(|i| i.id == from_id) else {
        return;
    };
    let Some(to) = items.iter().position(|i| i.id == to_id) else {
        return;
    };
    if from == to {
        return;
    }
    let item = items.remove(from);
    items.insert(to, item);
}

/// Parses a path string into its corresponding Route enum variant.
/// Delegates to the `Routable`-derived `FromStr` so the route table is
/// defined in one place (`routes.rs`).
fn parse_route_from_path(path: &str) -> Option<Route> {
    match path.parse::<Route>() {
        Ok(route) if !matches!(route, Route::PageNotFound { .. }) => Some(route),
        _ => None,
    }
}

const fn should_restore_last_route(current_route: &Route) -> bool {
    matches!(current_route, Route::Ai)
}

/// A single draggable navigation link.
#[component]
fn NavItem(
    nav_item_data: NavItemData,
    dragging: Signal<NavItemData>,
    mut is_dragging: Signal<bool>,
    dock_rect: Signal<Option<DockRect>>,
) -> Element {
    // Track touch origin for drag-threshold detection (preserves tap-to-navigate).
    let mut touch_start = use_signal(|| None::<(f64, f64)>);
    // Cached dock dimensions set at touch-start to avoid reading NAV_BAR_ITEMS at ~60 fps.
    let mut cached_dock_info = use_signal(|| (0usize, 0usize));

    let end_touch = move |_: TouchEvent| {
        touch_start.set(None);
        if is_dragging() {
            is_dragging.set(false);
            persist_nav_order();
        }
    };

    rsx! {
        div {
            class: "relative landscape:max-h-16 flex flex-col items-center justify-center",
            draggable: true,
            oncontextmenu: move |e| e.prevent_default(),

            // ── Desktop drag events ──
            ondragstart: {
                let data = nav_item_data;
                move |_| {
                    dragging.set(data);
                    is_dragging.set(true);
                }
            },
            ondragover: {
                let data = nav_item_data;
                move |e| {
                    displace_item(dragging.read().id, data.id);
                    e.prevent_default();
                }
            },
            ondrop: move |_| {
                is_dragging.set(false);
                persist_nav_order();
            },
            ondragend: move |_| is_dragging.set(false),

            // ── Touch drag events (iOS / mobile) ──
            ontouchstart: {
                let data = nav_item_data;
                move |e: TouchEvent| {
                    if let Some(t) = e.data().touches().into_iter().next() {
                        touch_start.set(Some((t.client_coordinates().x, t.client_coordinates().y)));
                    }
                    dragging.set(data);
                    let items_len = NAV_BAR_ITEMS.peek().len();
                    let dock_len = items_len.min(DOCK_ITEMS_COUNT);
                    cached_dock_info.set((dock_len, dock_len + usize::from(items_len > DOCK_ITEMS_COUNT)));
                }
            },
            ontouchmove: move |e: TouchEvent| {
                let Some(touch) = e.data().touches().into_iter().next() else { return };
                let Some((sx, sy)) = *touch_start.read() else { return };
                let (x, y) = (touch.client_coordinates().x, touch.client_coordinates().y);

                // Only start drag after finger moves past threshold
                if !is_dragging() {
                    if (x - sx).hypot(y - sy) < DRAG_THRESHOLD { return; }
                    is_dragging.set(true);
                }
                e.prevent_default();

                // Slot-based hit-testing against cached dock rect
                let Some(rect) = *dock_rect.read() else { return };
                let (dock_len, total) = *cached_dock_info.peek();
                let (coord, size) = if rect.w > rect.h {
                    (x - rect.x, rect.w)
                } else {
                    (y - rect.y, rect.h)
                };
                if coord < 0.0 || coord > size { return; }
                // SAFETY: coord and size are non-negative pixel values (guarded above); total is a small dock item count.
                // Precision loss from usize→f64 is irrelevant for counts <20. Result is clamped to dock bounds.
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
                let slot = (coord / (size / total as f64)) as usize;
                let target = NAV_BAR_ITEMS.peek().get(slot.min(dock_len.saturating_sub(1))).map(|t| t.id);
                if let Some(id) = target {
                    displace_item(dragging.read().id, id);
                }
            },
            ontouchend: end_touch,
            ontouchcancel: end_touch,

            span { class: "{nav_item_data.icon} text-base", "aria-hidden": "true" }
            if nav_item_data.id == NavItemId::Chat && !PENDING_INVITES.read().is_empty() {
                span { class: "badge badge-xs badge-accent absolute top-0 right-1" }
            }
            span { class: "dock-label text-center", "{nav_item_data.label}" }

            Link {
                draggable: false,
                class: "nav-link absolute inset-0 select-none",
                to: nav_item_data.route,
                active_class: "dock-active",
            }
        }
    }
}

/// Dock navigation section — isolated so drag-induced `NAV_BAR_ITEMS` writes
/// only re-render the dock, not the full layout (Outlet, `ActivityBar`, etc.).
#[component]
fn DockSection() -> Element {
    let dragging = use_signal(NavItemData::default);
    let is_dragging = use_signal(bool::default);
    let mut dock_rect: Signal<Option<DockRect>> = use_signal(|| None);

    let nav_bar_items = &*NAV_BAR_ITEMS.read();
    let (dock_items, more_items) = split_nav_items(nav_bar_items);
    let has_more = !more_items.is_empty();

    rsx! {
        // `display: contents` keeps children as direct flex items of the parent
        // while isolating signal subscriptions in this component.
        div {
            class: "contents",
            class: if is_dragging() { "nav-reordering" },
            // Hidden checkbox for the "More" popup. A <label for="show-more-toggle">
            // toggles it; `peer-checked:` classes on siblings control visibility
            // of the overflow panel and its backdrop, all without Rust signals.
            input {
                id: "show-more-toggle",
                r#type: "checkbox",
                class: "peer hidden",
                "aria-hidden": "true",
                tabindex: "-1",
            }
            {has_more.then(|| rsx! {
                // Backdrop: invisible by default, becomes visible + pointer-active via peer-checked.
                label {
                    r#for: "show-more-toggle",
                    class: "fixed inset-0 z-1 cursor-default opacity-0 invisible peer-checked:opacity-100 peer-checked:visible pointer-events-none peer-checked:pointer-events-auto transition-opacity duration-100",
                }
                // Overflow panel: positioned with bottom/inset instead of translate to avoid ghost offset.
                div { class: "fixed inset-x-0 mx-auto w-full landscape:w-sm z-2 pointer-events-none transition-all duration-100 opacity-0 invisible -bottom-full peer-checked:opacity-100 peer-checked:visible peer-checked:bottom-14 landscape:peer-checked:bottom-0 rounded-t-box border border-b-0 border-neutral bg-base-200 shadow-xl pt-2 pb-1",
                    // Bottom-sheet handle
                    div { class: "mx-auto mb-2 h-1 w-10 rounded-full bg-neutral" }
                    div { class: "dock grid grid-cols-5 auto-rows-[3.5rem] gap-2 w-full pointer-events-auto",
                        {more_items.iter().map(|item| rsx! {
                            NavItem {
                                key: "{item.label}",
                                nav_item_data: *item,
                                dragging,
                                is_dragging,
                                dock_rect,
                            }
                        })}
                    }
                }
            })}
            // Primary dock: portrait=bottom, landscape=left sidebar.
            nav {
                class: "dock dock-sm z-3 landscape:order-first landscape:absolute landscape:top-0 landscape:left-0 landscape:h-full landscape:w-16 landscape:flex landscape:flex-col",
                "aria-label": "Main navigation",
                onmounted: move |e: MountedEvent| {
                    let data = e.data();
                    spawn(async move {
                        if let Ok(rect) = data.get_client_rect().await {
                            dock_rect.set(Some(DockRect {
                                x: rect.origin.x,
                                y: rect.origin.y,
                                w: rect.size.width,
                                h: rect.size.height,
                            }));
                        }
                    });
                },
                {dock_items.iter().map(|item| rsx! {
                    NavItem {
                        key: "{item.label}",
                        nav_item_data: *item,
                        dragging,
                        is_dragging,
                        dock_rect,
                    }
                })}
                { has_more
                    .then(|| rsx! {
                        label {
                            r#for: "show-more-toggle",
                            class: "relative landscape:max-h-16 cursor-pointer flex flex-col items-center justify-center",
                            "aria-label": "Show more navigation items",
                            span { class: "icon-[line-md--list-3-filled] text-base", "aria-hidden": "true" }
                            span { class: "dock-label text-center", "More" }
                        }
                    })}
                div { class: "hidden landscape:block landscape:flex-1" }
            }
        }
    }
}

/// Root layout wrapping all authenticated routes with a responsive dock nav.
#[component]
pub fn NavLayout() -> Element {
    let nav = use_navigator();
    let current_route: Route = use_route();
    let current_path = current_route.to_string();
    let restore_candidate = should_restore_last_route(&current_route);
    let refresh_signal = deep_link::use_runtime_refresh_signal();

    // One-time route restoration: navigate to the last active route from the
    // previous session after hydration has populated `LAST_ACTIVE_ROUTE`, but
    // only when the app entered through the default authenticated route and no
    // explicit deep-link action is still waiting to be handled.
    let mut restored = use_signal(|| false);
    use_effect(move || {
        if restored() || deep_link::has_pending_action() {
            return;
        }
        let last = LAST_ACTIVE_ROUTE.read().clone();
        if last.is_empty() {
            return;
        }
        restored.set(true);
        if !restore_candidate || last == current_path {
            return;
        }
        if let Some(route) = parse_route_from_path(&last) {
            nav.replace(route);
        }
    });

    let mut claimed_action = deep_link::use_claimed_action(deep_link::DeepLinkOwner::NavLayout);
    use_effect(move || {
        let _ = refresh_signal();
        if deep_link::pending_route() == Some(deep_link::DeepLinkRoute::Pairing) {
            let _ = deep_link::take_pending_action(deep_link::DeepLinkOwner::Pairing);
        }
        let Some(deep_link::DeepLinkAction::AddContact { username, dht_key }) = claimed_action()
        else {
            return;
        };
        claimed_action.set(None);
        spawn(async move {
            match add_contact(username.as_ref(), dht_key.as_ref()).await {
                Err(ChatInputError::ContactExists) => {
                    nav.replace(Route::Chat);
                }
                Err(e) => {
                    report_nonfatal(
                        "nav_layout.deep_link",
                        "Failed to add contact from deep link",
                        &e,
                    );
                    report_overlay_error(
                        "nav_layout.deep_link",
                        format!("Failed to add contact: {e}"),
                    );
                }
                Ok(()) => {
                    show_deep_link_toast(
                        format!("{} added", username.as_ref()),
                        share_urls::compact_identity(username.as_ref(), dht_key.as_ref()).into(),
                    );
                    nav.replace(Route::Chat);
                }
            }
        });
    });

    rsx! {
        DeepLinkToast {}
        div {
            class: "flex flex-col h-dvh overflow-hidden landscape:flex-row",
            DockSection {}
            div { class: "flex-1 overflow-y-auto landscape:pl-16 pt-[env(safe-area-inset-top)] pb-16 landscape:pb-0",
                main {
                    ErrorBoundary {
                        handle_error: move |error: ErrorContext| rsx! {
                            ErrorToast { error }
                        },
                        Outlet::<Route> {}
                    }
                }
            }
        }
    }
}
