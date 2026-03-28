//! Static definition of all navigation items shown in the dock / overflow menu.

/// Icon, label, and route path for a single navigation entry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NavItemData {
    pub icon: &'static str,
    pub label: &'static str,
    pub route: &'static str,
}

/// Canonical navigation items in their default display order.
pub static NAV_ITEMS: [NavItemData; 6] = [
    NavItemData {
        icon: "icon-[line-md--security-twotone]",
        label: "TOTP",
        route: "/totp",
    },
    NavItemData {
        icon: "icon-[line-md--lightbulb-twotone]",
        label: "AI",
        route: "/ai",
    },
    NavItemData {
        icon: "icon-[line-md--chat-twotone]",
        label: "Chat",
        route: "/chat",
    },
    NavItemData {
        icon: "icon-[line-md--calendar]",
        label: "Calendar",
        route: "/calendar",
    },
    NavItemData {
        icon: "icon-[line-md--phone-call-twotone]",
        label: "Calls",
        route: "/calls",
    },
    NavItemData {
        icon: "icon-[line-md--account]",
        label: "Account",
        route: "/account",
    },
];
