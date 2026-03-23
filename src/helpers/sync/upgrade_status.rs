use dioxus::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UpgradeDomain {
    #[default]
    None,
    Chat,
    Structured,
    Schema,
}

impl UpgradeDomain {
    pub fn display_name(self) -> &'static str {
        match self {
            UpgradeDomain::None => "",
            UpgradeDomain::Chat => "Chat data",
            UpgradeDomain::Structured => "App data",
            UpgradeDomain::Schema => "Schema",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct UpgradeStatus {
    pub is_upgrading: bool,
    pub items_total: u64,
    pub items_completed: u64,
    pub domain: UpgradeDomain,
}

pub static UPGRADE_STATUS: GlobalSignal<UpgradeStatus> = Signal::global(UpgradeStatus::default);

pub fn set_upgrade_status(domain: UpgradeDomain, total: u64) {
    let mut status = UPGRADE_STATUS.write();
    status.is_upgrading = true;
    status.domain = domain;
    status.items_total = total;
    status.items_completed = 0;
}

pub fn increment_upgrade_progress(count: u64) {
    UPGRADE_STATUS.write().items_completed += count;
}

pub fn clear_upgrade_status() {
    *UPGRADE_STATUS.write() = UpgradeStatus::default();
}
