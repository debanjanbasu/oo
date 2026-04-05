//! Veilid API lifecycle: singleton init, update processing.

mod api;
mod keys;
mod updates;

pub use api::{get_veilid_api, veilid_shutdown};
pub use keys::parse_record_key;
