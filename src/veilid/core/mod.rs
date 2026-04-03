//! Veilid API lifecycle: singleton init, update processing.

mod api;
mod updates;

pub use api::{get_veilid_api, veilid_shutdown};
