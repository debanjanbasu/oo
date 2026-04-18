//! Network status monitoring for offline-first applications.
//!
//! Tracks Veilid network connectivity and provides utilities for offline-aware operations.

use veilid_core::{AttachmentState, VeilidStateAttachment};

/// Network connectivity status.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NetworkStatus {
    /// Whether the node is currently attached to the network
    pub is_attached: bool,
    /// Quality of network attachment
    pub attachment_quality: AttachmentQuality,
    /// Whether public internet routing is ready
    pub public_internet_ready: bool,
    /// Whether local network routing is ready
    pub local_network_ready: bool,
}

/// Quality levels of network attachment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AttachmentQuality {
    /// Startup/default state before Veilid has reported attachment details.
    #[default]
    Unknown,
    /// Node is not attached to the network.
    Offline,
    /// Node is in the process of attaching.
    Connecting,
    Weak,
    Good,
    Strong,
    FullyAttached,
    OverAttached,
}

impl From<AttachmentState> for AttachmentQuality {
    fn from(state: AttachmentState) -> Self {
        match state {
            AttachmentState::Detached | AttachmentState::Detaching => Self::Offline,
            AttachmentState::Attaching => Self::Connecting,
            AttachmentState::AttachedWeak => Self::Weak,
            AttachmentState::AttachedGood => Self::Good,
            AttachmentState::AttachedStrong => Self::Strong,
            AttachmentState::FullyAttached => Self::FullyAttached,
            AttachmentState::OverAttached => Self::OverAttached,
        }
    }
}

impl NetworkStatus {
    /// Create a new network status from Veilid attachment state.
    pub fn from_attachment(attachment: &VeilidStateAttachment) -> Self {
        Self {
            is_attached: attachment.state.is_attached(),
            attachment_quality: attachment.state.into(),
            public_internet_ready: attachment.public_internet_ready,
            local_network_ready: attachment.local_network_ready,
        }
    }
}
