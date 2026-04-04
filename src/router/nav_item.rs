//! Static definition of all navigation items shown in the dock / overflow menu.

use std::str::FromStr;

/// Typed identifier for navigation items — replaces string-based label matching.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum NavItemId {
    #[default]
    Ai,
    Totp,
    Chat,
    Calendar,
    Calls,
    Account,
}

impl NavItemId {
    /// String representation for persistence and DHT sync.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ai => "AI",
            Self::Totp => "TOTP",
            Self::Chat => "Chat",
            Self::Calendar => "Calendar",
            Self::Calls => "Calls",
            Self::Account => "Account",
        }
    }
}

impl FromStr for NavItemId {
    type Err = ();
    fn from_str(s: &str) -> Result<Self, ()> {
        match s {
            "AI" => Ok(Self::Ai),
            "TOTP" => Ok(Self::Totp),
            "Chat" => Ok(Self::Chat),
            "Calendar" => Ok(Self::Calendar),
            "Calls" => Ok(Self::Calls),
            "Account" => Ok(Self::Account),
            _ => Err(()),
        }
    }
}

/// Icon, label, and route path for a single navigation entry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NavItemData {
    pub id: NavItemId,
    pub icon: &'static str,
    pub label: &'static str,
    pub route: &'static str,
}

/// Canonical navigation items in their default display order.
pub static NAV_ITEMS: [NavItemData; 6] = [
    NavItemData {
        id: NavItemId::Ai,
        icon: "icon-[line-md--lightbulb-twotone]",
        label: "AI",
        route: "/ai",
    },
    NavItemData {
        id: NavItemId::Totp,
        icon: "icon-[line-md--security-twotone]",
        label: "TOTP",
        route: "/totp",
    },
    NavItemData {
        id: NavItemId::Chat,
        icon: "icon-[line-md--chat-twotone]",
        label: "Chat",
        route: "/chat",
    },
    NavItemData {
        id: NavItemId::Calendar,
        icon: "icon-[line-md--calendar]",
        label: "Calendar",
        route: "/calendar",
    },
    NavItemData {
        id: NavItemId::Calls,
        icon: "icon-[line-md--phone-call-twotone]",
        label: "Calls",
        route: "/calls",
    },
    NavItemData {
        id: NavItemId::Account,
        icon: "icon-[line-md--account]",
        label: "Account",
        route: "/account",
    },
];
