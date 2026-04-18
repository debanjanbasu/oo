use anyhow::{Context, Result, bail};
use veilid_core::{
    BarePublicKey, BareSignature, KeyPair, PublicKey, RecordKey, Signature, bytes::Bytes,
};

use crate::{config, veilid::core::get_veilid_api};

/// Compact binary signal sent via `app_message`. No CRDT, no compression —
/// these are ephemeral hints, not durable data.
///
/// Conversation-scoped signals carry an appended sender proof because Veilid
/// private routes do not expose a trusted sender identity when sender privacy
/// is enabled.
#[derive(Debug, Clone)]
pub enum PeerSignal {
    /// Remote user started typing in conversation.
    ///
    /// `proof` is appended after `sender_identity` so older receivers still
    /// parse the legacy prefix and ignore trailing bytes.
    Typing {
        conv_key: RecordKey,
        sender_identity: RecordKey,
        proof: Option<SenderProof>,
    },
    /// Remote user stopped typing.
    ///
    /// `proof` is appended after `sender_identity` so older receivers still
    /// parse the legacy prefix and ignore trailing bytes.
    StopTyping {
        conv_key: RecordKey,
        sender_identity: RecordKey,
        proof: Option<SenderProof>,
    },
    /// Remote user read messages up to `timestamp`.
    ///
    /// `sender_identity` stays in the legacy extension slot and `proof` is
    /// appended after it so newer senders stay wire-compatible with older
    /// receivers that ignore trailing bytes.
    ReadUpTo {
        conv_key: RecordKey,
        sender_identity: Option<RecordKey>,
        timestamp: u64,
        proof: Option<SenderProof>,
    },
    /// New data written to conversation DHT record — pull immediately.
    ///
    /// `sender_identity` stays in the legacy extension slot and `proof` is
    /// appended after it so newer senders stay wire-compatible with older
    /// receivers that ignore trailing bytes.
    NewData {
        conv_key: RecordKey,
        sender_identity: Option<RecordKey>,
        member_subkey: u32,
        proof: Option<SenderProof>,
    },
    /// Invitation to join a new conversation.
    ///
    /// `proof` is appended after `inviter_key` so older receivers still parse
    /// the legacy prefix and ignore trailing bytes.
    ConversationInvite {
        manifest_key: RecordKey,
        inviter_key: RecordKey,
        proof: Option<SenderProof>,
    },
    /// Invite recipient acknowledges durable receipt of an invite.
    ///
    /// `proof` is appended after `invitee_key` so older receivers still parse
    /// the legacy prefix and ignore trailing bytes.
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

fn public_key_to_wire(buf: &mut Vec<u8>, key: &PublicKey) {
    buf.extend_from_slice(key.kind().bytes());
    #[expect(clippy::cast_possible_truncation)]
    let len = key.ref_value().len() as u16;
    buf.extend_from_slice(&len.to_le_bytes());
    buf.extend_from_slice(key.ref_value().as_ref());
}

fn public_key_from_wire(bytes: &[u8]) -> Result<(PublicKey, usize)> {
    if bytes.len() < config::crypto::CRYPTO_KIND_LEN + 2 {
        bail!("public key wire data too short: {}", bytes.len());
    }
    let kind = veilid_core::CryptoKind::from(<[u8; 4]>::try_from(
        &bytes[..config::crypto::CRYPTO_KIND_LEN],
    )?);
    let len_offset = config::crypto::CRYPTO_KIND_LEN;
    let len = usize::from(u16::from_le_bytes(
        bytes[len_offset..len_offset + 2]
            .try_into()
            .context("public key length bytes")?,
    ));
    let start = len_offset + 2;
    let end = start + len;
    if bytes.len() < end {
        bail!(
            "public key wire data too short for declared length: {} < {}",
            bytes.len(),
            end,
        );
    }
    Ok((
        PublicKey::new(kind, BarePublicKey::new(&bytes[start..end])),
        end,
    ))
}

fn signature_to_wire(buf: &mut Vec<u8>, signature: &Signature) {
    #[expect(clippy::cast_possible_truncation)]
    let len = signature.ref_value().len() as u16;
    buf.extend_from_slice(&len.to_le_bytes());
    buf.extend_from_slice(signature.ref_value().as_ref());
}

fn signature_from_wire(bytes: &[u8], kind: veilid_core::CryptoKind) -> Result<(Signature, usize)> {
    if bytes.len() < 2 {
        bail!("signature wire data too short: {}", bytes.len());
    }
    let len = usize::from(u16::from_le_bytes(
        bytes[..2].try_into().context("signature length bytes")?,
    ));
    let end = 2 + len;
    if bytes.len() < end {
        bail!(
            "signature wire data too short for declared length: {} < {}",
            bytes.len(),
            end,
        );
    }
    Ok((
        Signature::new(kind, BareSignature::new(&bytes[2..end])),
        end,
    ))
}

fn sender_proof_to_wire(buf: &mut Vec<u8>, proof: &SenderProof) {
    public_key_to_wire(buf, &proof.sender_public_key);
    signature_to_wire(buf, &proof.signature);
}

fn sender_proof_from_wire(bytes: &[u8]) -> Result<Option<SenderProof>> {
    if bytes.is_empty() {
        return Ok(None);
    }
    let (sender_public_key, used) = public_key_from_wire(bytes)?;
    let (signature, sig_used) = signature_from_wire(&bytes[used..], sender_public_key.kind())?;
    let total_used = used + sig_used;
    if bytes.len() != total_used {
        bail!(
            "unexpected trailing sender proof bytes: {}",
            bytes.len().saturating_sub(total_used)
        );
    }
    Ok(Some(SenderProof {
        sender_public_key,
        signature,
    }))
}

impl PeerSignal {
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

    pub(crate) const fn sender_identity(&self) -> Option<&RecordKey> {
        match self {
            Self::Typing {
                sender_identity, ..
            }
            | Self::StopTyping {
                sender_identity, ..
            }
            | Self::ConversationInvite {
                inviter_key: sender_identity,
                ..
            }
            | Self::ConversationInviteAck {
                invitee_key: sender_identity,
                ..
            } => Some(sender_identity),
            Self::ReadUpTo {
                sender_identity, ..
            }
            | Self::NewData {
                sender_identity, ..
            } => sender_identity.as_ref(),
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
        if !self.requires_sender_proof() || self.has_sender_proof() {
            return Ok(self.clone());
        }
        match self {
            Self::Typing {
                conv_key,
                sender_identity,
                ..
            } => Ok(Self::Typing {
                conv_key: conv_key.clone(),
                sender_identity: sender_identity.clone(),
                proof: Some(SenderProof::sign(&self.unsigned_bytes(), keypair).await?),
            }),
            Self::StopTyping {
                conv_key,
                sender_identity,
                ..
            } => Ok(Self::StopTyping {
                conv_key: conv_key.clone(),
                sender_identity: sender_identity.clone(),
                proof: Some(SenderProof::sign(&self.unsigned_bytes(), keypair).await?),
            }),
            Self::ReadUpTo {
                conv_key,
                sender_identity: Some(sender_identity),
                timestamp,
                ..
            } => Ok(Self::ReadUpTo {
                conv_key: conv_key.clone(),
                sender_identity: Some(sender_identity.clone()),
                timestamp: *timestamp,
                proof: Some(SenderProof::sign(&self.unsigned_bytes(), keypair).await?),
            }),
            Self::NewData {
                conv_key,
                sender_identity: Some(sender_identity),
                member_subkey,
                ..
            } => Ok(Self::NewData {
                conv_key: conv_key.clone(),
                sender_identity: Some(sender_identity.clone()),
                member_subkey: *member_subkey,
                proof: Some(SenderProof::sign(&self.unsigned_bytes(), keypair).await?),
            }),
            Self::ReadUpTo { .. } | Self::NewData { .. } => {
                bail!("conversation signal missing sender identity")
            }
            Self::ConversationInvite {
                manifest_key,
                inviter_key,
                ..
            } => Ok(Self::ConversationInvite {
                manifest_key: manifest_key.clone(),
                inviter_key: inviter_key.clone(),
                proof: Some(SenderProof::sign(&self.unsigned_bytes(), keypair).await?),
            }),
            Self::ConversationInviteAck {
                manifest_key,
                inviter_key,
                invitee_key,
                ..
            } => Ok(Self::ConversationInviteAck {
                manifest_key: manifest_key.clone(),
                inviter_key: inviter_key.clone(),
                invitee_key: invitee_key.clone(),
                proof: Some(SenderProof::sign(&self.unsigned_bytes(), keypair).await?),
            }),
        }
    }

    pub(crate) fn unsigned_bytes(&self) -> Vec<u8> {
        match self {
            Self::Typing {
                conv_key,
                sender_identity,
                ..
            } => {
                let mut buf = Vec::with_capacity(1 + config::crypto::RECORD_KEY_WIRE_LEN * 2);
                buf.push(SignalTag::Typing as u8);
                key_to_wire(&mut buf, conv_key);
                key_to_wire(&mut buf, sender_identity);
                buf
            }
            Self::StopTyping {
                conv_key,
                sender_identity,
                ..
            } => {
                let mut buf = Vec::with_capacity(1 + config::crypto::RECORD_KEY_WIRE_LEN * 2);
                buf.push(SignalTag::StopTyping as u8);
                key_to_wire(&mut buf, conv_key);
                key_to_wire(&mut buf, sender_identity);
                buf
            }
            Self::ReadUpTo {
                conv_key,
                sender_identity,
                timestamp,
                ..
            } => {
                let mut buf = Vec::with_capacity(
                    1 + config::crypto::RECORD_KEY_WIRE_LEN
                        + 8
                        + sender_identity
                            .as_ref()
                            .map_or(0, |_| config::crypto::RECORD_KEY_WIRE_LEN),
                );
                buf.push(SignalTag::ReadUpTo as u8);
                key_to_wire(&mut buf, conv_key);
                buf.extend_from_slice(&timestamp.to_le_bytes());
                if let Some(sender_identity) = sender_identity {
                    key_to_wire(&mut buf, sender_identity);
                }
                buf
            }
            Self::NewData {
                conv_key,
                sender_identity,
                member_subkey,
                ..
            } => {
                let mut buf = Vec::with_capacity(
                    1 + config::crypto::RECORD_KEY_WIRE_LEN
                        + 4
                        + sender_identity
                            .as_ref()
                            .map_or(0, |_| config::crypto::RECORD_KEY_WIRE_LEN),
                );
                buf.push(SignalTag::NewData as u8);
                key_to_wire(&mut buf, conv_key);
                buf.extend_from_slice(&member_subkey.to_le_bytes());
                if let Some(sender_identity) = sender_identity {
                    key_to_wire(&mut buf, sender_identity);
                }
                buf
            }
            Self::ConversationInvite {
                manifest_key,
                inviter_key,
                ..
            } => {
                let mut buf = Vec::with_capacity(1 + config::crypto::RECORD_KEY_WIRE_LEN * 2);
                buf.push(SignalTag::ConversationInvite as u8);
                key_to_wire(&mut buf, manifest_key);
                key_to_wire(&mut buf, inviter_key);
                buf
            }
            Self::ConversationInviteAck {
                manifest_key,
                inviter_key,
                invitee_key,
                ..
            } => {
                let mut buf = Vec::with_capacity(1 + config::crypto::RECORD_KEY_WIRE_LEN * 3);
                buf.push(SignalTag::ConversationInviteAck as u8);
                key_to_wire(&mut buf, manifest_key);
                key_to_wire(&mut buf, inviter_key);
                key_to_wire(&mut buf, invitee_key);
                buf
            }
        }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut buf = self.unsigned_bytes();
        if let Some(proof) = self.sender_proof() {
            sender_proof_to_wire(&mut buf, proof);
        }
        buf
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
                let (sender_identity, used) = key_from_wire(&bytes[key_end..])?;
                let proof = sender_proof_from_wire(&bytes[key_end + used..])?;
                Ok(Self::Typing {
                    conv_key,
                    sender_identity,
                    proof,
                })
            }
            SignalTag::StopTyping => {
                let (sender_identity, used) = key_from_wire(&bytes[key_end..])?;
                let proof = sender_proof_from_wire(&bytes[key_end + used..])?;
                Ok(Self::StopTyping {
                    conv_key,
                    sender_identity,
                    proof,
                })
            }
            SignalTag::ReadUpTo => {
                if bytes.len() < key_end + 8 {
                    bail!("ReadUpTo signal too short");
                }
                let ts_bytes: [u8; 8] = bytes[key_end..key_end + 8]
                    .try_into()
                    .context("timestamp bytes")?;
                let remaining = &bytes[key_end + 8..];
                let (sender_identity, proof) = if remaining.is_empty() {
                    (None, None)
                } else {
                    let (sender_identity, used) = key_from_wire(remaining)?;
                    let proof = sender_proof_from_wire(&remaining[used..])?;
                    (Some(sender_identity), proof)
                };
                Ok(Self::ReadUpTo {
                    conv_key,
                    sender_identity,
                    timestamp: u64::from_le_bytes(ts_bytes),
                    proof,
                })
            }
            SignalTag::NewData => {
                if bytes.len() < key_end + 4 {
                    bail!("NewData signal too short");
                }
                let subkey_bytes: [u8; 4] = bytes[key_end..key_end + 4]
                    .try_into()
                    .context("member_subkey bytes")?;
                let remaining = &bytes[key_end + 4..];
                let (sender_identity, proof) = if remaining.is_empty() {
                    (None, None)
                } else {
                    let (sender_identity, used) = key_from_wire(remaining)?;
                    let proof = sender_proof_from_wire(&remaining[used..])?;
                    (Some(sender_identity), proof)
                };
                Ok(Self::NewData {
                    conv_key,
                    sender_identity,
                    member_subkey: u32::from_le_bytes(subkey_bytes),
                    proof,
                })
            }
            SignalTag::ConversationInvite => {
                let (inviter_key, used) = key_from_wire(&bytes[key_end..])?;
                let proof = sender_proof_from_wire(&bytes[key_end + used..])?;
                Ok(Self::ConversationInvite {
                    manifest_key: conv_key,
                    inviter_key,
                    proof,
                })
            }
            SignalTag::ConversationInviteAck => {
                let (owner_key, used) = key_from_wire(&bytes[key_end..])?;
                let (ack_sender_key, ack_sender_used) = key_from_wire(&bytes[key_end + used..])?;
                let proof = sender_proof_from_wire(&bytes[key_end + used + ack_sender_used..])?;
                Ok(Self::ConversationInviteAck {
                    manifest_key: conv_key,
                    inviter_key: owner_key,
                    invitee_key: ack_sender_key,
                    proof,
                })
            }
        }
    }
}
