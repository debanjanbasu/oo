//! Low-level Veilid initialization tasks.

use dioxus::logger::tracing;
use crate::compression;

/// Initializes compression dictionaries and sample collectors.
pub fn init() -> anyhow::Result<()> {
    // Initialize compression dictionaries from embedded bytes
    if let Err(e) = compression::codec::init() {
        tracing::error!("Failed to init compression: {e}");
        return Err(e);
    }

    // Initialize sample collector for dictionary training
    if let Err(e) = compression::samples::init() {
        tracing::error!("Failed to init sample collector: {e}");
        return Err(e);
    }
    
    Ok(())
}
