//! Persistent app-level device identity.
//!
//! Generated once per install, stored in Veilid `TableDB`.
//! Used for multi-device routing, signal envelopes, and device management.

use std::{fmt::Write, sync::Arc};

use anyhow::Result;
use tokio::sync::OnceCell;

use crate::{helpers::encryption::crypto_system, veilid::table_store};

const DEVICE_TABLE: &str = "oo_device";
const DEVICE_KEY: &[u8] = b"device_id";
const LABEL_KEY: &[u8] = b"device_label";

static DEVICE_ID: OnceCell<Arc<str>> = OnceCell::const_new();

/// Returns the persistent device ID, generating one on first call.
pub async fn device_id() -> Result<Arc<str>> {
    DEVICE_ID
        .get_or_try_init(|| async {
            if let Some(bytes) = table_store::load_opt(DEVICE_TABLE, 1, 0, DEVICE_KEY).await?
                && let Ok(id) = String::from_utf8(bytes.to_vec())
                && id.len() == 32
            {
                return Ok(Arc::from(id));
            }
            let id = generate_device_id().await?;
            table_store::store(DEVICE_TABLE, 1, 0, DEVICE_KEY, id.as_bytes()).await?;
            Ok(Arc::from(id))
        })
        .await
        .cloned()
}

/// Returns the user-assigned device label, if any.
pub async fn device_label() -> Result<Option<String>> {
    if let Some(bytes) = table_store::load_opt(DEVICE_TABLE, 1, 0, LABEL_KEY).await?
        && let Ok(label) = String::from_utf8(bytes.to_vec())
        && !label.is_empty()
    {
        return Ok(Some(label));
    }
    Ok(None)
}

/// Persists a user-assigned device label alongside the device ID.
pub async fn set_device_label(label: &str) -> Result<()> {
    table_store::store(DEVICE_TABLE, 1, 0, LABEL_KEY, label.as_bytes()).await
}

/// Ensures a device label exists, setting a platform-based default if absent.
pub async fn ensure_device_label() -> Result<()> {
    if device_label().await?.is_some() {
        return Ok(());
    }
    set_device_label(default_platform_label()).await
}

/// Platform-based default label for new installs.
const fn default_platform_label() -> &'static str {
    #[cfg(target_os = "ios")]
    {
        "iPhone"
    }
    #[cfg(target_os = "android")]
    {
        "Android"
    }
    #[cfg(target_os = "macos")]
    {
        "Mac"
    }
    #[cfg(target_os = "windows")]
    {
        "Windows PC"
    }
    #[cfg(target_os = "linux")]
    {
        "Linux"
    }
    #[cfg(target_arch = "wasm32")]
    {
        "Browser"
    }
    #[cfg(not(any(
        target_os = "ios",
        target_os = "android",
        target_os = "macos",
        target_os = "windows",
        target_os = "linux",
        target_arch = "wasm32",
    )))]
    {
        compile_error!("default_platform_label: unsupported target — add a label for this platform")
    }
}

async fn generate_device_id() -> Result<String> {
    crypto_system!(cs);
    let nonce = cs.random_nonce();
    let bytes = nonce.bytes();
    let mut hex = String::with_capacity(32);
    for &b in &bytes[..16] {
        let _ = write!(hex, "{b:02x}");
    }
    Ok(hex)
}
