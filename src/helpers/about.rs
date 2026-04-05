//! Shared about content — generated at build time from `shared/about.json`.

include!(concat!(env!("OUT_DIR"), "/about_generated.rs"));
