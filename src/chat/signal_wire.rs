use anyhow::{Context, Result, bail};
use veilid_core::RecordKey;

/// Compact binary signal sent via `app_message`. No CRDT, no compression —
/// these are ephemeral hints, not durable data.
///
/// Wire format: `[1 byte tag][N byte conv_key_str][optional payload]`
/// Uses `TryFrom<&[u8]>` for `RecordKey` (typed key = 4 byte kind + 32 byte key).
#[derive(Debug, Clone)]
pub enum PeerSignal {
    /// Remote user started typing in conversation.
    Typing { conv_key: RecordKey },
    /// Remote user stopped typing.
    StopTyping { conv_key: RecordKey },
    /// Remote user read messages up to `timestamp`.
    ReadUpTo { conv_key: RecordKey, timestamp: u64 },
    /// New data written to conversation DHT record — pull immediately.
    NewData { conv_key: RecordKey, member_subkey: u32 },
    /// Invitation to join a new conversation.
    ConversationInvite { manifest_key: RecordKey, inviter_key: RecordKey },
}

const TAG_TYPING: u8 = 0x01;
const TAG_STOP_TYPING: u8 = 0x02;
const TAG_READ_UP_TO: u8 = 0x03;
const TAG_NEW_DATA: u8 = 0x04;
const TAG_CONVERSATION_INVITE: u8 = 0x05;

/// Fixed size of a `RecordKey` on the wire: 4 bytes kind + 32 bytes value.
const KEY_WIRE_LEN: usize = 4 + 32;

/// Writes a `RecordKey` as 36 fixed bytes: `[4B kind][32B key]`.
fn key_to_wire(buf: &mut Vec<u8>, key: &RecordKey) {
    buf.extend_from_slice(key.kind().bytes());
    buf.extend_from_slice(key.ref_value().ref_key().as_ref());
}

fn key_from_wire(bytes: &[u8]) -> Result<(RecordKey, usize)> {
    if bytes.len() < KEY_WIRE_LEN {
        bail!("key wire data too short: {} < {KEY_WIRE_LEN}", bytes.len());
    }
    Ok((
        RecordKey::new(
            veilid_core::CryptoKind::from(<[u8; 4]>::try_from(&bytes[..4])?),
            veilid_core::BareRecordKey::new(
                veilid_core::BareOpaqueRecordKey::from(&bytes[4..KEY_WIRE_LEN]),
                None,
            ),
        ),
        KEY_WIRE_LEN,
    ))
}

impl PeerSignal {
    pub fn to_bytes(&self) -> Vec<u8> {
        match self {
            Self::Typing { conv_key } => {
                let mut buf = Vec::with_capacity(1 + KEY_WIRE_LEN);
                buf.push(TAG_TYPING);
                key_to_wire(&mut buf, conv_key);
                buf
            }
            Self::StopTyping { conv_key } => {
                let mut buf = Vec::with_capacity(1 + KEY_WIRE_LEN);
                buf.push(TAG_STOP_TYPING);
                key_to_wire(&mut buf, conv_key);
                buf
            }
            Self::ReadUpTo {
                conv_key,
                timestamp,
            } => {
                let mut buf = Vec::with_capacity(1 + KEY_WIRE_LEN + 8);
                buf.push(TAG_READ_UP_TO);
                key_to_wire(&mut buf, conv_key);
                buf.extend_from_slice(&timestamp.to_le_bytes());
                buf
            }
            Self::NewData {
                conv_key,
                member_subkey,
            } => {
                let mut buf = Vec::with_capacity(1 + KEY_WIRE_LEN + 4);
                buf.push(TAG_NEW_DATA);
                key_to_wire(&mut buf, conv_key);
                buf.extend_from_slice(&member_subkey.to_le_bytes());
                buf
            }
            Self::ConversationInvite {
                manifest_key,
                inviter_key,
            } => {
                let mut buf = Vec::with_capacity(1 + KEY_WIRE_LEN * 2);
                buf.push(TAG_CONVERSATION_INVITE);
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
        let tag = bytes[0];
        let (conv_key, key_end) = key_from_wire(&bytes[1..])?;
        let key_end = key_end + 1; // offset past tag byte

        match tag {
            TAG_TYPING => Ok(Self::Typing { conv_key }),
            TAG_STOP_TYPING => Ok(Self::StopTyping { conv_key }),
            TAG_READ_UP_TO => {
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
            TAG_NEW_DATA => {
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
            TAG_CONVERSATION_INVITE => {
                let (inviter_key, _) = key_from_wire(&bytes[key_end..])?;
                Ok(Self::ConversationInvite {
                    manifest_key: conv_key,
                    inviter_key,
                })
            }
            _ => bail!("unknown signal tag: {tag:#x}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use veilid_core::{BareOpaqueRecordKey, BareRecordKey, CryptoKind};

    use super::*;

    fn sample_key(seed: u8) -> RecordKey {
        RecordKey::new(
            CryptoKind::from(*b"VLD0"),
            BareRecordKey::new(BareOpaqueRecordKey::from(&[seed; 32][..]), None),
        )
    }

    fn assert_record_key_eq(left: &RecordKey, right: &RecordKey) {
        assert_eq!(left.kind().bytes(), right.kind().bytes());
        assert_eq!(
            left.ref_value().ref_key().as_ref(),
            right.ref_value().ref_key().as_ref(),
        );
    }

    fn decode_signal(bytes: &[u8]) -> Option<PeerSignal> {
        let decoded = PeerSignal::from_bytes(bytes);
        assert!(decoded.is_ok());
        decoded.ok()
    }

    #[test]
    fn typing_round_trip_preserves_conversation_key() {
        let conv_key = sample_key(7);
        let bytes = PeerSignal::Typing {
            conv_key: conv_key.clone(),
        }
        .to_bytes();

        let decoded = decode_signal(&bytes);
        assert!(matches!(decoded, Some(PeerSignal::Typing { .. })));
        if let Some(PeerSignal::Typing {
            conv_key: decoded_key,
        }) = decoded
        {
            assert_record_key_eq(&decoded_key, &conv_key);
        }
    }

    #[test]
    fn conversation_invite_round_trip_preserves_keys() {
        let manifest_key = sample_key(21);
        let inviter_key = sample_key(42);
        let bytes = PeerSignal::ConversationInvite {
            manifest_key: manifest_key.clone(),
            inviter_key: inviter_key.clone(),
        }
        .to_bytes();

        let decoded = decode_signal(&bytes);
        assert!(matches!(decoded, Some(PeerSignal::ConversationInvite { .. })));
        if let Some(PeerSignal::ConversationInvite {
            manifest_key: decoded_manifest,
            inviter_key: decoded_inviter,
        }) = decoded
        {
            assert_record_key_eq(&decoded_manifest, &manifest_key);
            assert_record_key_eq(&decoded_inviter, &inviter_key);
        }
    }

    #[test]
    fn read_up_to_round_trip_preserves_timestamp() {
        let conv_key = sample_key(55);
        let bytes = PeerSignal::ReadUpTo {
            conv_key: conv_key.clone(),
            timestamp: 987_654,
        }
        .to_bytes();

        let decoded = decode_signal(&bytes);
        assert!(matches!(decoded, Some(PeerSignal::ReadUpTo { .. })));
        if let Some(PeerSignal::ReadUpTo {
            conv_key: decoded_key,
            timestamp,
        }) = decoded
        {
            assert_record_key_eq(&decoded_key, &conv_key);
            assert_eq!(timestamp, 987_654);
        }
    }

    #[test]
    fn new_data_round_trip_preserves_subkey() {
        let conv_key = sample_key(77);
        let bytes = PeerSignal::NewData {
            conv_key: conv_key.clone(),
            member_subkey: 1234,
        }
        .to_bytes();

        let decoded = decode_signal(&bytes);
        assert!(matches!(decoded, Some(PeerSignal::NewData { .. })));
        if let Some(PeerSignal::NewData {
            conv_key: decoded_key,
            member_subkey,
        }) = decoded
        {
            assert_record_key_eq(&decoded_key, &conv_key);
            assert_eq!(member_subkey, 1234);
        }
    }

    #[test]
    fn stop_typing_round_trip_preserves_conversation_key() {
        let conv_key = sample_key(91);
        let bytes = PeerSignal::StopTyping {
            conv_key: conv_key.clone(),
        }
        .to_bytes();

        let decoded = decode_signal(&bytes);
        assert!(matches!(decoded, Some(PeerSignal::StopTyping { .. })));
        if let Some(PeerSignal::StopTyping {
            conv_key: decoded_key,
        }) = decoded
        {
            assert_record_key_eq(&decoded_key, &conv_key);
        }
    }

    #[test]
    fn malformed_signal_payloads_are_rejected() {
        assert!(PeerSignal::from_bytes(&[0x01]).is_err());
        assert!(PeerSignal::from_bytes(&[0x99, 0, 0]).is_err());
    }
}
