#[cfg(target_os = "android")]
mod android_metadata {
    #[manganis::ffi("native/android")]
    extern "Kotlin" {
        pub type BiometricPlugin;
        pub fn canCheck(this: &BiometricPlugin) -> String;
        pub fn authenticate(this: &BiometricPlugin, reason: String) -> String;
    }

    const _: () = {
        let _ = canCheck as fn(&BiometricPlugin) -> String;
        let _ = authenticate as fn(&BiometricPlugin, String) -> String;
    };
}

use manganis::jni::objects::GlobalRef;

use crate::platform::android_plugin::{
    call_string_no_args, call_string_with_str_arg, load_activity_plugin,
};

pub struct BiometricPlugin {
    inner: GlobalRef,
}

impl BiometricPlugin {
    pub fn new() -> Result<Self, String> {
        load_activity_plugin("com.oo.BiometricPlugin", "BiometricPlugin")
            .map(|inner| Self { inner })
    }
}

pub fn canCheck(plugin: &BiometricPlugin) -> String {
    call_string_no_args(&plugin.inner, "BiometricPlugin", "canCheck").unwrap_or_default()
}

pub fn authenticate(plugin: &BiometricPlugin, reason: String) -> String {
    call_string_with_str_arg(
        &plugin.inner,
        "BiometricPlugin",
        "authenticate",
        reason.as_str(),
    )
    .unwrap_or_default()
}
