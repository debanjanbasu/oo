//! Low-level Veilid initialization tasks.

use crate::compression;

/// Initializes compression dictionaries and sample collectors.
pub fn init() -> anyhow::Result<()> {
    compression::codec::init()?;
    compression::samples::init()?;
    Ok(())
}
