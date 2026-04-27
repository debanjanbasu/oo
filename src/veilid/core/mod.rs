//! Veilid API lifecycle: singleton init, update processing.

mod api;
mod keys;
mod updates;

pub use api::{attach_network, ensure_local_api, get_veilid_api, veilid_shutdown};
pub use keys::parse_record_key;
