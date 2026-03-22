//! Low-level Veilid initialization tasks.

use dioxus::logger::tracing;
use crate::veilid;

/// Initializes compression dictionaries and sample collectors.
pub fn init() -> anyhow::Result<()> {
    // Initialize compression dictionaries from embedded bytes
    if let Err(e) = veilid::compression::init() {
        tracing::error!("Failed to init compression: {:?}", e);
        return Err(e);
    }
    
    // Initialize sample collector for dictionary training
    if let Err(e) = veilid::sample_collector::init() {
        tracing::error!("Failed to init sample collector: {:?}", e);
        return Err(e);
    }
    
    Ok(())
}
