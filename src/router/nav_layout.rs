use dioxus::prelude::*;

use crate::{router::nav_item::NavItemData, router::Route, APP_STATE, USER};

const DOCK_ITEMS_COUNT: usize = 4;

const fn split_nav_items(nav_bar_items: &[NavItemData]) -> (&[NavItemData], &[NavItemData]) {
    if nav_bar_items.len() > DOCK_ITEMS_COUNT {
        nav_bar_items.split_at(DOCK_ITEMS_COUNT)
    } else {
        (nav_bar_items, &[])
    }
}

#[component]
fn NavItem(nav_item_data: NavItemData, dragging: Signal<NavItemData>) -> Element {
    let mut drag_animation = use_signal(bool::default);
    let to = nav_item_data.route.clone();
    let label = nav_item_data.label.clone();
    let icon = nav_item_data.icon.clone();

    rsx! {
        div {
            class: format_args!(
                "landscape:max-h-16{}",
                if drag_animation() { " nav-dragging" } else { "" },
            ),
            draggable: true,
            ondragstart: {
                let nav_item_data = nav_item_data.clone();
                move |_| {
                    dragging.set(nav_item_data.clone());
                    drag_animation.set(true);
                }
            },
            ondragover: {
                move |e| {
                    let nav_bar_items = &APP_STATE.read().nav_bar_items;
                    let drag_pos = nav_bar_items.iter().position(|item| item == &dragging());
                    let drop_pos = nav_bar_items.iter().position(|item| item == &nav_item_data);
                    if let (Some(drag_pos), Some(drop_pos)) = (drag_pos, drop_pos) {
                        APP_STATE.write().nav_bar_items.swap(drag_pos, drop_pos);
                    }
                    e.prevent_default();
                }
            },
            ondrop: {
                move |_| {
                    drag_animation.set(false);
                    if let Some(user) = USER.read().as_ref() {
                        let username = user.username().to_string();
                        let state = APP_STATE.read().clone();
                        spawn(async move {
                            let _ = state.persist(&username).await;
                        });
                    }
                }
            },
            Link {
                draggable: true,
                class: "nav-link flex flex-col items-center justify-center",
                to,
                active_class: "dock-active",
                span { class: "{icon}" }
                span { class: "dock-label text-center", "{label}" }
            }
        }
    }
}

#[component]
pub fn NavLayout() -> Element {
    let dragging = use_signal(NavItemData::default);
    let nav_bar_items = &APP_STATE.read().nav_bar_items;
    let (dock_items, more_items) = split_nav_items(nav_bar_items);
    let has_more = !more_items.is_empty();

    rsx! {
        div { class: "flex flex-col h-screen landscape:flex-row",
            input {
                id: "show-more-toggle",
                r#type: "checkbox",
                class: "peer hidden",
            }

            {has_more.then(|| rsx! {
                label {
                    r#for: "show-more-toggle",
                    class: "fixed inset-0 z-1 bg-black/0 cursor-default opacity-0 invisible peer-checked:opacity-100 peer-checked:visible pointer-events-none peer-checked:pointer-events-auto transition-opacity duration-100",
                }
                div { class: "fixed left-1/2 -translate-x-1/2 bottom-16 landscape:bottom-0 w-full landscape:w-sm flex flex-col items-center z-2 pointer-events-none transition-transform duration-100 opacity-0 invisible translate-y-full peer-checked:opacity-100 peer-checked:visible peer-checked:translate-y-0 rounded-t-2xl border-2 border-dotted border-b-0 border-base-content p-4 bg-base-100",
                    div { class: "grid grid-cols-4 gap-2 p-2",
                        {more_items.iter().map(|item| rsx! {
                            NavItem { key: "{item.label}", nav_item_data: item.clone(), dragging }
                        })}
                    }
                }
            })}

            div { class: "dock z-3 order-last landscape:order-first landscape:absolute landscape:left-0 landscape:h-full landscape:w-16 landscape:flex landscape:flex-col",
                {dock_items.iter().map(|item| rsx! {
                    NavItem { key: "{item.label}", nav_item_data: item.clone(), dragging }
                })}
                {has_more.then(|| rsx! {
                    label {
                        r#for: "show-more-toggle",
                        class: "landscape:max-h-16 cursor-pointer flex flex-col items-center justify-center",
                        span { class: "icon-[line-md--list-3-filled]" }
                        span { class: "dock-label text-center", "More" }
                    }
                })}
                div { class: "hidden landscape:block landscape:flex-1" }
            }

            div { class: "flex-1 overflow-y-auto landscape:pl-16", Outlet::<Route> {} }
        }
    }
}
