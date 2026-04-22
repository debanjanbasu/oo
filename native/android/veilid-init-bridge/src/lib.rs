//! Tiny Android-only JNI bridge for Veilid startup.
//!
//! Why this exists:
//! - Veilid requires an explicit Android init call (`veilid_core_setup_android`) so it can
//!   capture the Java VM + application context before `api_startup()`.
//! - Our main app crate keeps `unsafe_code = deny`, while JNI exports require an unsafe export
//!   boundary (`#[unsafe(no_mangle)]`).
//! - Manganis helps with Rust -> Kotlin calls, but this specific path is Kotlin -> Rust.
//!
//! Keep this crate tiny and delete it if upstream tooling ever gives us a safer/common path.

#[unsafe(no_mangle)]
#[allow(non_snake_case)]
pub extern "system" fn Java_dev_dioxus_main_MainActivity_initVeilidAndroid(
    env: jni::EnvUnowned,
    _activity: jni::objects::JObject,
    ctx: jni::objects::JObject,
) {
    veilid_core::veilid_core_setup_android(env, ctx);
}
