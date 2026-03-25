//! Main app navigation layout with a bottom dock, drag-and-drop reorder,
//! and a hidden-checkbox popup for overflow items.

use crate::{
    components::{ActivityLine, ErrorToast, NetworkStatusBar, SyncStatusModal},
    helpers::{async_utils, spawn},
    models::app_state::AppState,
    router::nav_item::NavItemData,
    router::Route,
    LAST_ACTIVE_ROUTE, NAV_BAR_ITEMS, USER,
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

/// Moves item at `from_label` to the position of `to_label`, shifting others.
fn displace_item(from_label: &str, to_label: &str) {
    if from_label == to_label {
        return;
    }
    let mut items = NAV_BAR_ITEMS.write();
    let Some(from) = items.iter().position(|i| i.label == from_label) else {
        return;
    };
    let Some(to) = items.iter().position(|i| i.label == to_label) else {
        return;
    };
    let item = items.remove(from);
    items.insert(to, item);
}

/// Persists current nav order to storage.
fn persist_nav_order() {
    if let Some(username) = USER.peek().as_ref().map(|u| u.username().to_string()) {
        AppState {
            nav_bar_items: NAV_BAR_ITEMS.peek().clone(),
            last_active_route: LAST_ACTIVE_ROUTE.peek().clone(),
        }
        .enqueue_persist(username);
    }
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
                    displace_item(dragging.read().label, data.label);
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
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
                let slot = (coord / (size / total as f64)) as usize;
                let target = NAV_BAR_ITEMS.peek().get(slot.min(dock_len.saturating_sub(1))).map(|t| t.label);
                if let Some(label) = target {
                    displace_item(dragging.read().label, label);
                }
            },
            ontouchend: move |_| {
                touch_start.set(None);
                if is_dragging() {
                    is_dragging.set(false);
                    persist_nav_order();
                }
            },
            ontouchcancel: move |_| {
                touch_start.set(None);
                if is_dragging() {
                    is_dragging.set(false);
                    persist_nav_order();
                }
            },

            span { class: "{nav_item_data.icon}", "aria-hidden": "true" }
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

/// Root layout wrapping all authenticated routes with a responsive dock nav.
#[component]
pub fn NavLayout() -> Element {
    let dragging = use_signal(NavItemData::default);
    let is_dragging = use_signal(bool::default);
    let mut dock_rect: Signal<Option<DockRect>> = use_signal(|| None);
    let nav = use_navigator();

    // One-time route restoration: navigate to the last active route from the
    // previous session. Uses peek() to avoid subscribing to LAST_ACTIVE_ROUTE
    // (prevents reactive re-runs on every route change).
    let mut restored = use_signal(|| false);
    use_effect(move || {
        if restored() {
            return;
        }
        let last = LAST_ACTIVE_ROUTE.peek().clone();
        if last.is_empty() {
            return; // Not hydrated yet — check again below after hydration
        }
        restored.set(true);
        if last == "/" {
            return;
        }
        let route = match last.as_str() {
            "/totp" => Route::Totp,
            "/chat" => Route::Chat,
            "/ai" => Route::Ai,
            "/calendar" => Route::Calendar,
            "/calls" => Route::Calls,
            "/account" | "/account/" => Route::Account,
            "/account/profile" => Route::Profile,
            "/account/security" => Route::Security,
            "/account/pair" => Route::Pairing,
            other if other.starts_with("/chat/") => Route::ChatConversation {
                conversation_key: other.trim_start_matches("/chat/").to_string(),
            },
            _ => return,
        };
        nav.replace(route);
    });

    // Second-chance: after hydration completes, LAST_ACTIVE_ROUTE will be set.
    // Re-check once by subscribing to USER (already subscribed for hydration).
    use_effect(move || {
        if restored() {
            return;
        }
        if USER.read().is_none() {
            return;
        }
        // User is hydrated — trigger the restoration effect by forcing a re-run.
        // Toggle restored twice to force the first effect to re-check.
        // Actually, just do the navigation here directly.
        let last = LAST_ACTIVE_ROUTE.peek().clone();
        if last.is_empty() || last == "/" {
            restored.set(true);
            return;
        }
        restored.set(true);
        let route = match last.as_str() {
            "/totp" => Route::Totp,
            "/chat" => Route::Chat,
            "/ai" => Route::Ai,
            "/calendar" => Route::Calendar,
            "/calls" => Route::Calls,
            "/account" | "/account/" => Route::Account,
            "/account/profile" => Route::Profile,
            "/account/security" => Route::Security,
            "/account/pair" => Route::Pairing,
            other if other.starts_with("/chat/") => Route::ChatConversation {
                conversation_key: other.trim_start_matches("/chat/").to_string(),
            },
            _ => return,
        };
        nav.replace(route);
    });

    // Persist last active route whenever navigation changes.
    let current_route: Route = use_route();
    let mut last_persisted = use_signal(String::new);
    use_effect(move || {
        let path = current_route.to_string();
        if *last_persisted.peek() == path {
            return;
        }
        last_persisted.set(path.clone());
        *LAST_ACTIVE_ROUTE.write() = path;
        persist_nav_order();
    });

    let nav_bar_items = &*NAV_BAR_ITEMS.read();
    let (dock_items, more_items) = split_nav_items(nav_bar_items);
    let has_more = !more_items.is_empty();

    rsx! {
            div {
                class: "flex flex-col h-dvh overflow-hidden landscape:flex-row",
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
                        class: "fixed inset-0 z-1 bg-black/0 cursor-default opacity-0 invisible peer-checked:opacity-100 peer-checked:visible pointer-events-none peer-checked:pointer-events-auto transition-opacity duration-100",
                    }
                    // Overflow panel: positioned with bottom/inset instead of translate to avoid ghost offset.
                    div { class: "fixed inset-x-0 mx-auto w-full landscape:w-sm z-2 pointer-events-none transition-all duration-100 opacity-0 invisible -bottom-full peer-checked:opacity-100 peer-checked:visible peer-checked:bottom-16 landscape:peer-checked:bottom-0 rounded-t-2xl border-2 border-dotted border-b-0 border-base-content pt-2 bg-base-100",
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
                    class: "dock z-3 landscape:order-first landscape:absolute landscape:top-0 landscape:left-0 landscape:h-full landscape:w-16 landscape:flex landscape:flex-col",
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
                                span { class: "icon-[line-md--list-3-filled]", "aria-hidden": "true" }
                                span { class: "dock-label text-center", "More" }
                            }
                        })}
                    div { class: "hidden landscape:block landscape:flex-1" }
                }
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
    NetworkStatusBar {}
    ActivityLine {}
    SyncStatusModal {}
            }
        }
}
