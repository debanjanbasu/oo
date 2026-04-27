use anyhow::{Context, Result, bail};
use veilid_core::{KeyPair, PublicKey, RecordKey, Signature, bytes::Bytes};

use crate::veilid::core::get_veilid_api;

#[path = "wire_io.rs"]
mod wire_io;

/// Compact binary signal sent via `app_message`. No CRDT, no compression —
/// these are ephemeral hints, not durable data.
///
/// Conversation-scoped signals carry a sender proof because Veilid private
/// routes do not expose a trusted sender identity when sender privacy is
/// enabled.
#[derive(Debug, Clone)]
pub enum PeerSignal {
    /// Remote user started typing in conversation.
    Typing {
        conv_key: RecordKey,
        sender_identity: RecordKey,
        proof: Option<SenderProof>,
    },
    /// Remote user stopped typing.
    StopTyping {
        conv_key: RecordKey,
        sender_identity: RecordKey,
        proof: Option<SenderProof>,
    },
    /// Remote user read messages up to `timestamp`.
    ReadUpTo {
        conv_key: RecordKey,
        sender_identity: RecordKey,
        timestamp: u64,
        proof: Option<SenderProof>,
    },
    /// New data written to conversation DHT record — pull immediately.
    NewData {
        conv_key: RecordKey,
        sender_identity: RecordKey,
        member_subkey: u32,
        proof: Option<SenderProof>,
    },
    /// Invitation to join a new conversation.
    ConversationInvite {
        manifest_key: RecordKey,
        inviter_key: RecordKey,
        proof: Option<SenderProof>,
    },
    /// Invite recipient acknowledges durable receipt of an invite.
    ConversationInviteAck {
        manifest_key: RecordKey,
        inviter_key: RecordKey,
        invitee_key: RecordKey,
        proof: Option<SenderProof>,
    },
}

/// Sender proof signed by the sender's identity-record writer keypair.
#[derive(Debug, Clone)]
pub struct SenderProof {
    pub(crate) sender_public_key: PublicKey,
    pub(crate) signature: Signature,
}

impl SenderProof {
    pub(crate) async fn sign(message: &[u8], keypair: &KeyPair) -> Result<Self> {
        let api = get_veilid_api().await?;
        let crypto = api.crypto()?;
        let Some(crypto) = crypto.get_async(keypair.kind()) else {
            bail!(
                "unsupported crypto kind for sender proof: {}",
                keypair.kind()
            );
        };
        let sender_public_key = keypair.key();
        let signature = crypto
            .sign(
                &sender_public_key,
                &keypair.secret(),
                Bytes::copy_from_slice(message),
            )
            .await
            .context("failed to sign sender proof")?;
        Ok(Self {
            sender_public_key,
            signature,
        })
    }

    pub(crate) async fn verify(&self, message: &[u8]) -> Result<bool> {
        let api = get_veilid_api().await?;
        let crypto = api.crypto()?;
        let Some(crypto) = crypto.get_async(self.sender_public_key.kind()) else {
            bail!(
                "unsupported crypto kind for sender proof verification: {}",
                self.sender_public_key.kind(),
            );
        };
        crypto
            .verify(
                &self.sender_public_key,
                Bytes::copy_from_slice(message),
                &self.signature,
            )
            .await
            .context("failed to verify sender proof")
    }
}

/// Wire protocol tag identifying the signal type.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SignalTag {
    Typing = 0x01,
    StopTyping = 0x02,
    ReadUpTo = 0x03,
    NewData = 0x04,
    ConversationInvite = 0x05,
    ConversationInviteAck = 0x06,
}

impl TryFrom<u8> for SignalTag {
    type Error = u8;
    fn try_from(value: u8) -> Result<Self, u8> {
        match value {
            0x01 => Ok(Self::Typing),
            0x02 => Ok(Self::StopTyping),
            0x03 => Ok(Self::ReadUpTo),
            0x04 => Ok(Self::NewData),
            0x05 => Ok(Self::ConversationInvite),
            0x06 => Ok(Self::ConversationInviteAck),
            other => Err(other),
        }
    }
}

impl PeerSignal {
    /// Attach a sender proof to this signal, consuming `self`.
    /// Returns the same variant with the `proof` field set.
    #[must_use]
    pub(crate) fn set_proof(self, proof: SenderProof) -> Self {
        match self {
            Self::Typing {
                conv_key,
                sender_identity,
                ..
            } => Self::Typing {
                conv_key,
                sender_identity,
                proof: Some(proof),
            },
            Self::StopTyping {
                conv_key,
                sender_identity,
                ..
            } => Self::StopTyping {
                conv_key,
                sender_identity,
                proof: Some(proof),
            },
            Self::ReadUpTo {
                conv_key,
                sender_identity,
                timestamp,
                ..
            } => Self::ReadUpTo {
                conv_key,
                sender_identity,
                timestamp,
                proof: Some(proof),
            },
            Self::NewData {
                conv_key,
                sender_identity,
                member_subkey,
                ..
            } => Self::NewData {
                conv_key,
                sender_identity,
                member_subkey,
                proof: Some(proof),
            },
            Self::ConversationInvite {
                manifest_key,
                inviter_key,
                ..
            } => Self::ConversationInvite {
                manifest_key,
                inviter_key,
                proof: Some(proof),
            },
            Self::ConversationInviteAck {
                manifest_key,
                inviter_key,
                invitee_key,
                ..
            } => Self::ConversationInviteAck {
                manifest_key,
                inviter_key,
                invitee_key,
                proof: Some(proof),
            },
        }
    }

    pub(crate) const fn kind_name(&self) -> &'static str {
        match self {
            Self::Typing { .. } => "Typing",
            Self::StopTyping { .. } => "StopTyping",
            Self::ReadUpTo { .. } => "ReadUpTo",
            Self::NewData { .. } => "NewData",
            Self::ConversationInvite { .. } => "ConversationInvite",
            Self::ConversationInviteAck { .. } => "ConversationInviteAck",
        }
    }

    pub(crate) const fn conversation_key(&self) -> &RecordKey {
        match self {
            Self::Typing { conv_key, .. }
            | Self::StopTyping { conv_key, .. }
            | Self::ReadUpTo { conv_key, .. }
            | Self::NewData { conv_key, .. } => conv_key,
            Self::ConversationInvite { manifest_key, .. }
            | Self::ConversationInviteAck { manifest_key, .. } => manifest_key,
        }
    }

    pub(crate) const fn sender_identity(&self) -> &RecordKey {
        match self {
            Self::Typing {
                sender_identity, ..
            }
            | Self::StopTyping {
                sender_identity, ..
            }
            | Self::ReadUpTo {
                sender_identity, ..
            }
            | Self::NewData {
                sender_identity, ..
            }
            | Self::ConversationInvite {
                inviter_key: sender_identity,
                ..
            }
            | Self::ConversationInviteAck {
                invitee_key: sender_identity,
                ..
            } => sender_identity,
        }
    }

    pub(crate) const fn sender_proof(&self) -> Option<&SenderProof> {
        match self {
            Self::Typing { proof, .. }
            | Self::StopTyping { proof, .. }
            | Self::ReadUpTo { proof, .. }
            | Self::NewData { proof, .. }
            | Self::ConversationInvite { proof, .. }
            | Self::ConversationInviteAck { proof, .. } => proof.as_ref(),
        }
    }

    pub(crate) const fn requires_sender_proof(&self) -> bool {
        matches!(
            self,
            Self::Typing { .. }
                | Self::StopTyping { .. }
                | Self::ReadUpTo { .. }
                | Self::NewData { .. }
                | Self::ConversationInvite { .. }
                | Self::ConversationInviteAck { .. }
        )
    }

    pub(crate) const fn has_sender_proof(&self) -> bool {
        self.sender_proof().is_some()
    }

    pub(crate) async fn with_sender_proof(&self, keypair: &KeyPair) -> Result<Self> {
        wire_io::with_sender_proof(self, keypair).await
    }

    pub(crate) fn unsigned_bytes(&self) -> Vec<u8> {
        wire_io::unsigned_bytes(self)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        wire_io::to_bytes(self)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        wire_io::from_bytes(bytes)
    }
}
