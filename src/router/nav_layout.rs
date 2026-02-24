//! Main app navigation layout with a bottom dock, drag-and-drop reorder,
//! and a hidden-checkbox popup for overflow items.

use crate::{APP_STATE, USER, components::ErrorToast, router::Route, router::nav_item::NavItemData};
use dioxus::prelude::*;

/// Maximum number of items shown directly in the dock; extras go into a "More" popup.
const DOCK_ITEMS_COUNT: usize = 4;

/// Splits nav items into dock-visible and overflow groups.
const fn split_nav_items(nav_bar_items: &[NavItemData]) -> (&[NavItemData], &[NavItemData]) {
    if nav_bar_items.len() > DOCK_ITEMS_COUNT {
        nav_bar_items.split_at(DOCK_ITEMS_COUNT)
    } else {
        (nav_bar_items, &[])
    }
}

/// A single draggable navigation link.
///
/// Drag-and-drop reorder: `ondragstart` captures the dragged item into a shared
/// signal, `ondragover` swaps positions in `APP_STATE.nav_bar_items` when the
/// cursor enters a different item, and `ondrop`/`ondragend` clear the dragging flag.
#[component]
fn NavItem(
    nav_item_data: NavItemData,
    dragging: Signal<NavItemData>,
    mut dirty: Signal<bool>,
    mut is_dragging: Signal<bool>,
) -> Element {
    rsx! {
        div {
            class: "relative landscape:max-h-16 flex flex-col items-center justify-center",
            draggable: true,
            ondragstart: {
                let data = nav_item_data.clone();
                move |_| {
                    dragging.set(data.clone());
                    is_dragging.set(true);
                }
            },
            ondragover: {
                let data = nav_item_data.clone();
                move |e| {
                    let positions = {
                        let state = APP_STATE.read();
                        let dragging = dragging.read();
                        let drag_pos = state
                            .nav_bar_items
                            .iter()
                            .position(|item| item == &*dragging);
                        let drop_pos = state
                            .nav_bar_items
                            .iter()
                            .position(|item| item == &data);
                        drag_pos.zip(drop_pos)
                    };
                    if let Some((drag_pos, drop_pos)) = positions
                        && drag_pos != drop_pos
                    {
                        APP_STATE.write().nav_bar_items.swap(drag_pos, drop_pos);
                        dirty.set(true);
                    }
                    e.prevent_default();
                }
            },
            ondragenter: move |e| e.prevent_default(),
            ondragend: move |_| is_dragging.set(false),

            // Icon and Label are NOT children of Link to prevent re-animation
            // when the Link re-renders for active state changes.
            span { class: "{nav_item_data.icon}", "aria-hidden": "true" }
            span { class: "dock-label text-center", "{nav_item_data.label}" }

            Link {
                draggable: false,
                class: "nav-link absolute inset-0 select-none",
                to: nav_item_data.route.clone(),
                active_class: "dock-active",
            }
        }
    }
}

/// Root layout wrapping all authenticated routes with a responsive dock nav.
#[component]
pub fn NavLayout() -> Element {
    let dragging = use_signal(NavItemData::default);
    let mut dirty = use_signal(bool::default);
    let is_dragging = use_signal(bool::default);

    // Persist last active route whenever navigation changes.
    let current_route: Route = use_route();
    use_effect(move || {
        let path = current_route.to_string();
        let mut state = APP_STATE.write();
        if state.last_active_route == path {
            return;
        }
        state.last_active_route = path;
        let state = state.clone();
        if let Some(user) = USER.read().as_ref() {
            let username = user.username().to_string();
            spawn(async move {
                let _ = state.persist(&username).await;
            });
        }
    });

    // Persist nav bar order after drag-and-drop reorder completes.
    use_effect(move || {
        if !dirty() {
            return;
        }
        dirty.set(false);
        if let Some(user) = USER.read().as_ref() {
            let username = user.username().to_string();
            let state = APP_STATE.read().clone();
            spawn(async move {
                let _ = state.persist(&username).await;
            });
        }
    });

    let nav_bar_items = &APP_STATE.read().nav_bar_items;
    let (dock_items, more_items) = split_nav_items(nav_bar_items);
    let has_more = !more_items.is_empty();

    rsx! {
        div {
            class: "flex flex-col h-screen landscape:flex-row",
            // Hidden checkbox tracks drag state; CSS uses #nav-drag-toggle:checked
            // to apply visual feedback (e.g. opacity changes) during reorder.
            input {
                id: "nav-drag-toggle",
                r#type: "checkbox",
                class: "hidden",
                "aria-hidden": "true",
                tabindex: "-1",
                checked: is_dragging(),
            }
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
                                nav_item_data: item.clone(),
                                dragging,
                                dirty,
                                is_dragging,
                            }
                        })}
                    }
                }
            })}
            // Primary dock: portrait=bottom, landscape=left sidebar.
            nav {
                class: "dock z-3 order-last landscape:order-first landscape:absolute landscape:top-0 landscape:left-0 landscape:h-full landscape:w-16 landscape:flex landscape:flex-col",
                "aria-label": "Main navigation",
                {dock_items.iter().map(|item| rsx! {
                    NavItem {
                        key: "{item.label}",
                        nav_item_data: item.clone(),
                        dragging,
                        dirty,
                        is_dragging,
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
            div { class: "flex-1 overflow-y-auto landscape:pl-16",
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
