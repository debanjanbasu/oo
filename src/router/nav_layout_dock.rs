use dioxus::prelude::*;

use crate::{
    NAV_BAR_ITEMS,
    chat::invite::PENDING_INVITES,
    helpers::spawn,
    router::nav_item::{NavItemData, NavItemId},
};

/// Maximum number of items shown directly in the dock; extras go into a "More" popup.
const DOCK_ITEMS_COUNT: usize = 4;

/// Minimum px of finger movement before a touch becomes a drag.
const DRAG_THRESHOLD: f64 = 10.0;

/// Shared class list for the landscape/mobile "More" overflow sheet.
const MORE_SHEET_CLASS: &str = "fixed inset-x-0 mx-auto w-full landscape:left-[calc(50%+2rem)] landscape:right-auto landscape:mx-0 landscape:w-sm landscape:-translate-x-1/2 z-2 pointer-events-none transition-all duration-100 opacity-0 invisible -bottom-full peer-checked:opacity-100 peer-checked:visible peer-checked:bottom-14 landscape:peer-checked:bottom-0 rounded-t-box border border-b-0 border-neutral bg-base-200 shadow-xl pt-2 pb-1";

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

#[component]
fn NavItem(
    nav_item_data: NavItemData,
    dragging: Signal<NavItemData>,
    mut is_dragging: Signal<bool>,
    dock_rect: Signal<Option<DockRect>>,
) -> Element {
    let mut touch_start = use_signal(|| None::<(f64, f64)>);
    let mut cached_dock_info = use_signal(|| (0usize, 0usize));

    let end_touch = move |_: TouchEvent| {
        touch_start.set(None);
        is_dragging.set(false);
    };

    rsx! {
        div {
            class: "relative landscape:max-h-16 flex flex-col items-center justify-center",
            draggable: true,
            oncontextmenu: move |e| e.prevent_default(),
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
            },
            ondragend: move |_| is_dragging.set(false),
            ontouchstart: {
                let data = nav_item_data;
                move |e: TouchEvent| {
                    if let Some(t) = e.data().touches().into_iter().next() {
                        touch_start.set(Some((t.client_coordinates().x, t.client_coordinates().y)));
                    }
                    dragging.set(data);
                    let items_len = NAV_BAR_ITEMS.peek().len();
                    let dock_len = items_len.min(DOCK_ITEMS_COUNT);
                    cached_dock_info
                        .set((dock_len, dock_len + usize::from(items_len > DOCK_ITEMS_COUNT)));
                }
            },
            ontouchmove: move |e: TouchEvent| {
                let Some(touch) = e.data().touches().into_iter().next() else { return };
                let Some((sx, sy)) = *touch_start.read() else { return };
                let (x, y) = (touch.client_coordinates().x, touch.client_coordinates().y);
                if !is_dragging() {
                    if (x - sx).hypot(y - sy) < DRAG_THRESHOLD {
                        return;
                    }
                    is_dragging.set(true);
                }
                e.prevent_default();
                let Some(rect) = *dock_rect.read() else { return };
                let (dock_len, total) = *cached_dock_info.peek();
                let (coord, size) = if rect.w > rect.h {
                    (x - rect.x, rect.w)
                } else {
                    (y - rect.y, rect.h)
                };
                if coord < 0.0 || coord > size {
                    return;
                }
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    clippy::cast_precision_loss
                )]
                let slot = (coord / (size / total as f64)) as usize;
                let target = NAV_BAR_ITEMS
                    .peek()
                    .get(slot.min(dock_len.saturating_sub(1)))
                    .map(|t| t.id);
                if let Some(id) = target {
                    displace_item(dragging.read().id, id);
                }
            },
            ontouchend: end_touch,
            ontouchcancel: end_touch,

            span { class: "{nav_item_data.icon} text-base", "aria-hidden": "true" }
            if nav_item_data.id == NavItemId::Chat {
                ChatInviteBadge {}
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

/// Isolated badge component so only this subscribes to `PENDING_INVITES`.
#[component]
fn ChatInviteBadge() -> Element {
    if PENDING_INVITES.read().is_empty() {
        return Ok(VNode::placeholder());
    }
    rsx! { span { class: "badge badge-xs badge-accent absolute top-0 right-1" } }
}

#[component]
pub(super) fn DockSection() -> Element {
    let dragging = use_signal(NavItemData::default);
    let is_dragging = use_signal(bool::default);
    let mut dock_rect: Signal<Option<DockRect>> = use_signal(|| None);

    let nav_bar_items = &*NAV_BAR_ITEMS.read();
    let (dock_items, more_items) = split_nav_items(nav_bar_items);
    let has_more = !more_items.is_empty();

    rsx! {
        div {
            class: "contents",
            class: if is_dragging() { "nav-reordering" },
            input {
                id: "show-more-toggle",
                r#type: "checkbox",
                class: "peer hidden",
                "aria-hidden": "true",
                tabindex: "-1",
            }
            {has_more.then(|| rsx! {
                label {
                    r#for: "show-more-toggle",
                    class: "fixed inset-0 z-1 cursor-default opacity-0 invisible peer-checked:opacity-100 peer-checked:visible pointer-events-none peer-checked:pointer-events-auto transition-opacity duration-100",
                }
                div { class: MORE_SHEET_CLASS,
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
                { has_more.then(|| rsx! {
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

#[cfg(test)]
mod tests {
    use super::MORE_SHEET_CLASS;

    #[test]
    fn landscape_more_sheet_centers_over_content_column() {
        assert!(MORE_SHEET_CLASS.contains("landscape:left-[calc(50%+2rem)]"));
        assert!(MORE_SHEET_CLASS.contains("landscape:right-auto"));
        assert!(MORE_SHEET_CLASS.contains("landscape:mx-0"));
        assert!(MORE_SHEET_CLASS.contains("landscape:-translate-x-1/2"));
    }
}
