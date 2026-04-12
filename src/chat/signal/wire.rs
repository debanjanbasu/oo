use anyhow::{Context, Result, bail};
use veilid_core::RecordKey;

use crate::config;

/// Compact binary signal sent via `app_message`. No CRDT, no compression —
/// these are ephemeral hints, not durable data.
///
/// Wire format: `[1 byte tag][N byte conv_key_str][optional payload]`
/// Uses `TryFrom<&[u8]>` for `RecordKey` (typed key = 4 byte kind + 32 byte key).
#[derive(Debug, Clone)]
pub enum PeerSignal {
    /// Remote user started typing in conversation.
    Typing {
        conv_key: RecordKey,
        sender_identity: RecordKey,
    },
    /// Remote user stopped typing.
    StopTyping {
        conv_key: RecordKey,
        sender_identity: RecordKey,
    },
    /// Remote user read messages up to `timestamp`.
    ReadUpTo { conv_key: RecordKey, timestamp: u64 },
    /// New data written to conversation DHT record — pull immediately.
    NewData {
        conv_key: RecordKey,
        member_subkey: u32,
    },
    /// Invitation to join a new conversation.
    ConversationInvite {
        manifest_key: RecordKey,
        inviter_key: RecordKey,
    },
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
            other => Err(other),
        }
    }
}

/// Writes a `RecordKey` as 36 fixed bytes: `[4B kind][32B key]`.
fn key_to_wire(buf: &mut Vec<u8>, key: &RecordKey) {
    buf.extend_from_slice(key.kind().bytes());
    buf.extend_from_slice(key.ref_value().ref_key().as_ref());
}

fn key_from_wire(bytes: &[u8]) -> Result<(RecordKey, usize)> {
    if bytes.len() < config::crypto::RECORD_KEY_WIRE_LEN {
        bail!(
            "key wire data too short: {} < {}",
            bytes.len(),
            config::crypto::RECORD_KEY_WIRE_LEN
        );
    }
    Ok((
        RecordKey::new(
            veilid_core::CryptoKind::from(<[u8; 4]>::try_from(&bytes[..4])?),
            veilid_core::BareRecordKey::new(
                veilid_core::BareOpaqueRecordKey::from(
                    &bytes[4..config::crypto::RECORD_KEY_WIRE_LEN],
                ),
                None,
            ),
        ),
        config::crypto::RECORD_KEY_WIRE_LEN,
    ))
}

impl PeerSignal {
    pub fn to_bytes(&self) -> Vec<u8> {
        match self {
            Self::Typing {
                conv_key,
                sender_identity,
            } => {
                let mut buf =
                    Vec::with_capacity(1 + config::crypto::RECORD_KEY_WIRE_LEN * 2);
                buf.push(SignalTag::Typing as u8);
                key_to_wire(&mut buf, conv_key);
                key_to_wire(&mut buf, sender_identity);
                buf
            }
            Self::StopTyping {
                conv_key,
                sender_identity,
            } => {
                let mut buf =
                    Vec::with_capacity(1 + config::crypto::RECORD_KEY_WIRE_LEN * 2);
                buf.push(SignalTag::StopTyping as u8);
                key_to_wire(&mut buf, conv_key);
                key_to_wire(&mut buf, sender_identity);
                buf
            }
            Self::ReadUpTo {
                conv_key,
                timestamp,
            } => {
                let mut buf =
                    Vec::with_capacity(1 + config::crypto::RECORD_KEY_WIRE_LEN + 8);
                buf.push(SignalTag::ReadUpTo as u8);
                key_to_wire(&mut buf, conv_key);
                buf.extend_from_slice(&timestamp.to_le_bytes());
                buf
            }
            Self::NewData {
                conv_key,
                member_subkey,
            } => {
                let mut buf =
                    Vec::with_capacity(1 + config::crypto::RECORD_KEY_WIRE_LEN + 4);
                buf.push(SignalTag::NewData as u8);
                key_to_wire(&mut buf, conv_key);
                buf.extend_from_slice(&member_subkey.to_le_bytes());
                buf
            }
            Self::ConversationInvite {
                manifest_key,
                inviter_key,
            } => {
                let mut buf =
                    Vec::with_capacity(1 + config::crypto::RECORD_KEY_WIRE_LEN * 2);
                buf.push(SignalTag::ConversationInvite as u8);
                key_to_wire(&mut buf, manifest_key);
                key_to_wire(&mut buf, inviter_key);
                buf
            }
        }
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < 2 {
            bail!("signal too short: {} bytes", bytes.len());
        }
        let tag = SignalTag::try_from(bytes[0])
            .map_err(|t| anyhow::anyhow!("unknown signal tag: {t:#x}"))?;
        let (conv_key, key_end) = key_from_wire(&bytes[1..])?;
        let key_end = key_end + 1; // offset past tag byte

        match tag {
            SignalTag::Typing => {
                let (sender_identity, _) = key_from_wire(&bytes[key_end..])?;
                Ok(Self::Typing {
                    conv_key,
                    sender_identity,
                })
            }
            SignalTag::StopTyping => {
                let (sender_identity, _) = key_from_wire(&bytes[key_end..])?;
                Ok(Self::StopTyping {
                    conv_key,
                    sender_identity,
                })
            }
            SignalTag::ReadUpTo => {
                if bytes.len() < key_end + 8 {
                    bail!("ReadUpTo signal too short");
                }
                let ts_bytes: [u8; 8] = bytes[key_end..key_end + 8]
                    .try_into()
                    .context("timestamp bytes")?;
                Ok(Self::ReadUpTo {
                    conv_key,
                    timestamp: u64::from_le_bytes(ts_bytes),
                })
            }
            SignalTag::NewData => {
                if bytes.len() < key_end + 4 {
                    bail!("NewData signal too short");
                }
                let subkey_bytes: [u8; 4] = bytes[key_end..key_end + 4]
                    .try_into()
                    .context("member_subkey bytes")?;
                Ok(Self::NewData {
                    conv_key,
                    member_subkey: u32::from_le_bytes(subkey_bytes),
                })
            }
            SignalTag::ConversationInvite => {
                let (inviter_key, _) = key_from_wire(&bytes[key_end..])?;
                Ok(Self::ConversationInvite {
                    manifest_key: conv_key,
                    inviter_key,
                })
            }
        }
    }
}
