//! Veilid API lifecycle: singleton init, update processing.

use std::str::FromStr;

use anyhow::{Context, Result};
use veilid_core::RecordKey;

mod api;
mod updates;

pub use api::{attach_network, ensure_local_api, get_veilid_api, veilid_shutdown};

/// Parse a base64 DHT record key string with a descriptive error.
pub fn parse_record_key(input: &str) -> Result<RecordKey> {
    RecordKey::from_str(input).with_context(|| format!("Invalid record key: {input}"))
}
