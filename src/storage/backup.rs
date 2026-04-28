//! Encrypted backup export and import.
//!
//! **Format (v1):**
//! ```text
//! [4B magic "OOBK"][4B version u32 LE]
//! [remaining: nonce-prefixed AEAD ciphertext]
//! ```
//!
//! Encryption uses the session's `dht_secret` (password-derived via Argon2 +
//! app pepper). Export is zero-prompt (key already in memory). Import requires
//! the user to enter their password to re-derive the same key.
//!
//! Decrypted payload:
//! ```text
//! [4B section_count u32 LE]
//! per section:
//!   [1B model_id_len][model_id bytes][4B data_len u32 LE][data bytes]
//! ```

use anyhow::{Context, Result, bail};
use veilid_core::SharedSecret;

use crate::helpers::{
    async_utils::spawn_blocking,
    encryption::{
        crypto_system_sync, decrypt_with_nonce, derive_dht_secret_from_password, encrypt_with_nonce,
    },
};

const MAGIC: &[u8; 4] = b"OOBK";
const VERSION: u32 = 1;

/// Model ID for the identity+keypair section in a backup.
pub const IDENTITY_SECTION_ID: &str = "identity";

/// A named section within a backup bundle.
pub struct BackupSection {
    pub model_id: &'static str,
    pub data: Vec<u8>,
}

/// Serialized identity snapshot included in backups.
///
/// Contains everything needed to fully restore a user's identity on a new device.
pub struct IdentityBackup {
    pub username: String,
    pub dht_key: String,
    pub account_id: String,
    /// AEAD nonce for the encrypted keypair (24 bytes).
    pub keypair_nonce: [u8; 24],
    /// AEAD-encrypted keypair ciphertext (encrypted with `dht_secret`).
    pub keypair_ciphertext: Vec<u8>,
}

impl IdentityBackup {
    /// Encode to binary for inclusion in a backup section.
    pub fn encode(&self) -> Vec<u8> {
        let mut buf = Vec::new();
        encode_str(&mut buf, &self.username);
        encode_str(&mut buf, &self.dht_key);
        encode_str(&mut buf, &self.account_id);
        buf.extend_from_slice(&self.keypair_nonce);
        buf.extend_from_slice(&self.keypair_ciphertext);
        buf
    }

    /// Decode from binary backup section data.
    pub fn decode(data: &[u8]) -> Result<Self> {
        let mut offset = 0;
        let username = decode_str(data, &mut offset)?;
        let dht_key = decode_str(data, &mut offset)?;
        let account_id = decode_str(data, &mut offset)?;
        if offset + 24 > data.len() {
            bail!("Identity section truncated (nonce)");
        }
        let mut keypair_nonce = [0u8; 24];
        keypair_nonce.copy_from_slice(&data[offset..offset + 24]);
        offset += 24;
        let keypair_ciphertext = data[offset..].to_vec();
        if keypair_ciphertext.is_empty() {
            bail!("Identity section has empty keypair ciphertext");
        }
        Ok(Self {
            username,
            dht_key,
            account_id,
            keypair_nonce,
            keypair_ciphertext,
        })
    }
}

fn encode_str(buf: &mut Vec<u8>, s: &str) {
    #[allow(clippy::cast_possible_truncation)]
    let len = s.len() as u32;
    buf.extend_from_slice(&len.to_le_bytes());
    buf.extend_from_slice(s.as_bytes());
}

fn decode_str(data: &[u8], offset: &mut usize) -> Result<String> {
    if *offset + 4 > data.len() {
        bail!("Identity section truncated (string length)");
    }
    let len = u32::from_le_bytes(data[*offset..*offset + 4].try_into()?) as usize;
    *offset += 4;
    if *offset + len > data.len() {
        bail!("Identity section truncated (string data)");
    }
    let s = std::str::from_utf8(&data[*offset..*offset + len])
        .context("Invalid UTF-8 in identity section")?
        .to_string();
    *offset += len;
    Ok(s)
}

/// Produces an encrypted backup file from the given sections.
///
/// Uses the session's pre-derived `dht_secret` — no password prompt needed.
pub async fn export_backup(secret: &SharedSecret, sections: Vec<BackupSection>) -> Result<Vec<u8>> {
    let payload = encode_payload(&sections);

    let ciphertext = spawn_blocking({
        let secret = secret.clone();
        move || {
            let cs = crypto_system_sync()?;
            encrypt_with_nonce(&payload, &secret, &cs)
        }
    })
    .await??;

    let mut out = Vec::with_capacity(4 + 4 + ciphertext.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend(ciphertext);
    Ok(out)
}

/// Decrypts a backup file and returns its sections.
///
/// Re-derives the encryption key from the password (used at import time on a
/// new device where the session secret isn't yet available).
pub async fn import_backup(password: &str, file: &[u8]) -> Result<Vec<(String, Vec<u8>)>> {
    let ciphertext = parse_header(file)?;
    let secret = derive_dht_secret_from_password(password).await?;

    let plaintext = spawn_blocking({
        let ciphertext = ciphertext.to_vec();
        let secret = secret;
        move || {
            let cs = crypto_system_sync()?;
            decrypt_with_nonce(&ciphertext, &secret, &cs)
        }
    })
    .await?
    .context("Wrong password or corrupted backup file")?;

    decode_payload(&plaintext)
}

fn parse_header(file: &[u8]) -> Result<&[u8]> {
    if file.len() < 8 {
        bail!("File too small to be a valid backup");
    }
    if &file[..4] != MAGIC {
        bail!("Not a valid backup file");
    }
    let version = u32::from_le_bytes(file[4..8].try_into()?);
    if version != VERSION {
        bail!("Unsupported backup version {version}");
    }
    Ok(&file[8..])
}

fn encode_payload(sections: &[BackupSection]) -> Vec<u8> {
    let mut buf = Vec::new();
    #[allow(clippy::cast_possible_truncation)]
    let count = sections.len() as u32;
    buf.extend_from_slice(&count.to_le_bytes());
    for section in sections {
        let id_bytes = section.model_id.as_bytes();
        #[allow(clippy::cast_possible_truncation)]
        buf.push(id_bytes.len() as u8);
        buf.extend_from_slice(id_bytes);
        #[allow(clippy::cast_possible_truncation)]
        let data_len = section.data.len() as u32;
        buf.extend_from_slice(&data_len.to_le_bytes());
        buf.extend_from_slice(&section.data);
    }
    buf
}

fn decode_payload(data: &[u8]) -> Result<Vec<(String, Vec<u8>)>> {
    if data.len() < 4 {
        bail!("Backup payload too short");
    }
    let count = u32::from_le_bytes(data[..4].try_into()?) as usize;
    let mut offset = 4;
    let mut sections = Vec::with_capacity(count);

    for _ in 0..count {
        if offset >= data.len() {
            bail!("Backup payload truncated (section header)");
        }
        let id_len = data[offset] as usize;
        offset += 1;
        if offset + id_len > data.len() {
            bail!("Backup payload truncated (model id)");
        }
        let model_id =
            std::str::from_utf8(&data[offset..offset + id_len]).context("Invalid model ID")?;
        offset += id_len;
        if offset + 4 > data.len() {
            bail!("Backup payload truncated (data len)");
        }
        let data_len = u32::from_le_bytes(data[offset..offset + 4].try_into()?) as usize;
        offset += 4;
        if offset + data_len > data.len() {
            bail!("Backup payload truncated (data)");
        }
        sections.push((model_id.to_string(), data[offset..offset + data_len].to_vec()));
        offset += data_len;
    }
    Ok(sections)
}
