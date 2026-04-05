//! Record-key parsing helpers.

use std::str::FromStr;

use anyhow::{Context, Result};
use veilid_core::RecordKey;

pub fn parse_record_key(input: &str) -> Result<RecordKey> {
    RecordKey::from_str(input)
        .with_context(|| format!("Invalid record key: {input}"))
}
