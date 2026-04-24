#![recursion_limit = "256"]

pub mod config;

#[path = "user/validation.rs"]
pub mod validation;

#[path = "helpers/time.rs"]
pub mod helpers_time;
#[path = "helpers/totp.rs"]
pub mod helpers_totp;
#[path = "platform/share_urls.rs"]
pub mod platform_share_urls;

pub mod helpers {
    pub use crate::{helpers_time as time, helpers_totp as totp};
}

pub mod platform {
    pub use crate::platform_share_urls as share_urls;
}
