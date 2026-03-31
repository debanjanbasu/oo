//! Upgrade status tracking for background storage migration.

use dioxus::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UpgradeDomain {
    #[default]
    None,
    Chat,
    Structured,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UpgradeState {
    #[default]
    Idle,
    InProgress {
        domain: UpgradeDomain,
        total: u64,
        completed: u64,
    },
}

impl UpgradeState {
    pub const fn is_upgrading(&self) -> bool {
        matches!(self, Self::InProgress { .. })
    }

    pub const fn progress(&self) -> (u64, u64) {
        match self {
            Self::InProgress {
                total, completed, ..
            } => (*total, *completed),
            Self::Idle => (0, 0),
        }
    }
}

pub static UPGRADE_STATUS: GlobalSignal<UpgradeState> = Signal::global(UpgradeState::default);

pub fn set_upgrade_status(domain: UpgradeDomain, total: u64) {
    *UPGRADE_STATUS.write() = UpgradeState::InProgress {
        domain,
        total,
        completed: 0,
    };
}

pub fn increment_upgrade_progress(count: u64) {
    UPGRADE_STATUS.with_mut(|s| {
        if let UpgradeState::InProgress { completed, .. } = s {
            *completed += count;
        }
    });
}

pub fn clear_upgrade_status() {
    *UPGRADE_STATUS.write() = UpgradeState::Idle;
}
