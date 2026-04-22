use anyhow::{Context, Result, bail};
use veilid_core::{BarePublicKey, BareSignature, KeyPair, PublicKey, RecordKey, Signature};

use crate::config;

use super::{PeerSignal, SenderProof, SignalTag};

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

fn sender_proof_from_wire(bytes: &[u8]) -> Result<SenderProof> {
    if bytes.is_empty() {
        bail!("missing sender proof bytes");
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
    Ok(SenderProof {
        sender_public_key,
        signature,
    })
}

pub(super) async fn with_sender_proof(
    signal: &PeerSignal,
    keypair: &KeyPair,
) -> Result<PeerSignal> {
    if !signal.requires_sender_proof() || signal.has_sender_proof() {
        return Ok(signal.clone());
    }

    let unsigned = unsigned_bytes(signal);
    match signal {
        PeerSignal::Typing {
            conv_key,
            sender_identity,
            ..
        } => Ok(PeerSignal::Typing {
            conv_key: conv_key.clone(),
            sender_identity: sender_identity.clone(),
            proof: Some(SenderProof::sign(&unsigned, keypair).await?),
        }),
        PeerSignal::StopTyping {
            conv_key,
            sender_identity,
            ..
        } => Ok(PeerSignal::StopTyping {
            conv_key: conv_key.clone(),
            sender_identity: sender_identity.clone(),
            proof: Some(SenderProof::sign(&unsigned, keypair).await?),
        }),
        PeerSignal::ReadUpTo {
            conv_key,
            sender_identity,
            timestamp,
            ..
        } => Ok(PeerSignal::ReadUpTo {
            conv_key: conv_key.clone(),
            sender_identity: sender_identity.clone(),
            timestamp: *timestamp,
            proof: Some(SenderProof::sign(&unsigned, keypair).await?),
        }),
        PeerSignal::NewData {
            conv_key,
            sender_identity,
            member_subkey,
            ..
        } => Ok(PeerSignal::NewData {
            conv_key: conv_key.clone(),
            sender_identity: sender_identity.clone(),
            member_subkey: *member_subkey,
            proof: Some(SenderProof::sign(&unsigned, keypair).await?),
        }),
        PeerSignal::ConversationInvite {
            manifest_key,
            inviter_key,
            ..
        } => Ok(PeerSignal::ConversationInvite {
            manifest_key: manifest_key.clone(),
            inviter_key: inviter_key.clone(),
            proof: Some(SenderProof::sign(&unsigned, keypair).await?),
        }),
        PeerSignal::ConversationInviteAck {
            manifest_key,
            inviter_key,
            invitee_key,
            ..
        } => Ok(PeerSignal::ConversationInviteAck {
            manifest_key: manifest_key.clone(),
            inviter_key: inviter_key.clone(),
            invitee_key: invitee_key.clone(),
            proof: Some(SenderProof::sign(&unsigned, keypair).await?),
        }),
    }
}

pub(super) fn unsigned_bytes(signal: &PeerSignal) -> Vec<u8> {
    match signal {
        PeerSignal::Typing {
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
        PeerSignal::StopTyping {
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
        PeerSignal::ReadUpTo {
            conv_key,
            sender_identity,
            timestamp,
            ..
        } => {
            let mut buf = Vec::with_capacity(1 + config::crypto::RECORD_KEY_WIRE_LEN * 2 + 8);
            buf.push(SignalTag::ReadUpTo as u8);
            key_to_wire(&mut buf, conv_key);
            buf.extend_from_slice(&timestamp.to_le_bytes());
            key_to_wire(&mut buf, sender_identity);
            buf
        }
        PeerSignal::NewData {
            conv_key,
            sender_identity,
            member_subkey,
            ..
        } => {
            let mut buf = Vec::with_capacity(1 + config::crypto::RECORD_KEY_WIRE_LEN * 2 + 4);
            buf.push(SignalTag::NewData as u8);
            key_to_wire(&mut buf, conv_key);
            buf.extend_from_slice(&member_subkey.to_le_bytes());
            key_to_wire(&mut buf, sender_identity);
            buf
        }
        PeerSignal::ConversationInvite {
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
        PeerSignal::ConversationInviteAck {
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

pub(super) fn to_bytes(signal: &PeerSignal) -> Vec<u8> {
    let mut buf = unsigned_bytes(signal);
    if let Some(proof) = signal.sender_proof() {
        public_key_to_wire(&mut buf, &proof.sender_public_key);
        signature_to_wire(&mut buf, &proof.signature);
    }
    buf
}

pub(super) fn from_bytes(bytes: &[u8]) -> Result<PeerSignal> {
    if bytes.len() < 2 {
        bail!("signal too short: {} bytes", bytes.len());
    }
    let tag =
        SignalTag::try_from(bytes[0]).map_err(|t| anyhow::anyhow!("unknown signal tag: {t:#x}"))?;
    let (conv_key, key_end) = key_from_wire(&bytes[1..])?;
    let key_end = key_end + 1;

    match tag {
        SignalTag::Typing => {
            let (sender_identity, used) = key_from_wire(&bytes[key_end..])?;
            let proof = sender_proof_from_wire(&bytes[key_end + used..])?;
            Ok(PeerSignal::Typing {
                conv_key,
                sender_identity,
                proof: Some(proof),
            })
        }
        SignalTag::StopTyping => {
            let (sender_identity, used) = key_from_wire(&bytes[key_end..])?;
            let proof = sender_proof_from_wire(&bytes[key_end + used..])?;
            Ok(PeerSignal::StopTyping {
                conv_key,
                sender_identity,
                proof: Some(proof),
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
            let (sender_identity, used) = key_from_wire(remaining)?;
            let proof = sender_proof_from_wire(&remaining[used..])?;
            Ok(PeerSignal::ReadUpTo {
                conv_key,
                sender_identity,
                timestamp: u64::from_le_bytes(ts_bytes),
                proof: Some(proof),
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
            let (sender_identity, used) = key_from_wire(remaining)?;
            let proof = sender_proof_from_wire(&remaining[used..])?;
            Ok(PeerSignal::NewData {
                conv_key,
                sender_identity,
                member_subkey: u32::from_le_bytes(subkey_bytes),
                proof: Some(proof),
            })
        }
        SignalTag::ConversationInvite => {
            let (inviter_key, used) = key_from_wire(&bytes[key_end..])?;
            let proof = sender_proof_from_wire(&bytes[key_end + used..])?;
            Ok(PeerSignal::ConversationInvite {
                manifest_key: conv_key,
                inviter_key,
                proof: Some(proof),
            })
        }
        SignalTag::ConversationInviteAck => {
            let (owner_key, used) = key_from_wire(&bytes[key_end..])?;
            let (ack_sender_key, ack_sender_used) = key_from_wire(&bytes[key_end + used..])?;
            let proof = sender_proof_from_wire(&bytes[key_end + used + ack_sender_used..])?;
            Ok(PeerSignal::ConversationInviteAck {
                manifest_key: conv_key,
                inviter_key: owner_key,
                invitee_key: ack_sender_key,
                proof: Some(proof),
            })
        }
    }
}
