//! User-domain validation helpers: credentials, onboarding, and device pairing.

pub use crate::pure_validation::{
    input_to_yyyymmdd, validate_dob, validate_pairing_password, validate_pairing_payload,
    validate_pairing_pin, validate_password, validate_pin, validate_username, yyyymmdd_to_input,
};
