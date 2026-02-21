use std::sync::LazyLock;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NavItemData {
    pub icon: String,
    pub label: String,
    pub route: String,
}

pub static NAV_ITEMS: LazyLock<Vec<NavItemData>> = LazyLock::new(|| {
    [
        ("icon-[line-md--security-twotone]", "TOTP", "/totp"),
        ("icon-[line-md--cog]", "Settings", "/settings"),
        ("icon-[line-md--chat-twotone]", "Chat", "/chat"),
        ("icon-[eos-icons--ai]", "AI", "/ai"),
    ]
    .iter()
    .map(|&(icon, label, route)| NavItemData {
        icon: icon.to_string(),
        label: label.to_string(),
        route: route.to_string(),
    })
    .collect()
});
