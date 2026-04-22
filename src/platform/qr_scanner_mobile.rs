#![allow(non_snake_case)]

use crate::platform::ffi_boundary::{normalize_ffi_result_string, parse_ffi_bool_result};

#[cfg(any(target_os = "ios", target_os = "macos"))]
#[manganis::ffi("native/apple")]
extern "Swift" {
    pub type QRScannerPlugin;
    pub fn canScan(this: &QRScannerPlugin) -> String;
    pub fn scanSync(this: &QRScannerPlugin) -> String;
}

#[cfg(target_os = "android")]
mod android_metadata {
    #[manganis::ffi("native/android")]
    extern "Kotlin" {
        pub type QRScannerPlugin;
        pub fn canScan(this: &QRScannerPlugin) -> String;
        pub fn scan(this: &QRScannerPlugin) -> String;
    }

    const _: () = {
        let _ = canScan as fn(&QRScannerPlugin) -> String;
        let _ = scan as fn(&QRScannerPlugin) -> String;
    };
}

#[cfg(target_os = "android")]
mod android_impl {
    use manganis::{
        android::with_activity,
        jni::objects::{GlobalRef, JClass, JString, JValue},
    };

    pub struct QRScannerPlugin {
        inner: GlobalRef,
    }

    impl QRScannerPlugin {
        pub fn new() -> Result<Self, String> {
            let inner_result = with_activity(|mut env, activity| {
                let class_loader = match env.call_method(
                    activity,
                    "getClassLoader",
                    "()Ljava/lang/ClassLoader;",
                    &[],
                ) {
                    Ok(value) => match value.l() {
                        Ok(loader) => loader,
                        Err(error) => {
                            return Some(Err(format!(
                                "Failed to read Activity class loader: {error:?}"
                            )));
                        }
                    },
                    Err(error) => {
                        return Some(Err(format!(
                            "Failed to call Activity.getClassLoader(): {error:?}"
                        )));
                    }
                };
                let class_name = match env.new_string("com.oo.QRScannerPlugin") {
                    Ok(value) => value,
                    Err(error) => {
                        return Some(Err(format!(
                            "Failed to create class name string: {error:?}"
                        )));
                    }
                };
                let plugin_class = match env.call_method(
                    &class_loader,
                    "loadClass",
                    "(Ljava/lang/String;)Ljava/lang/Class;",
                    &[JValue::Object(&class_name)],
                ) {
                    Ok(value) => match value.l() {
                        Ok(class_object) => JClass::from(class_object),
                        Err(error) => {
                            return Some(Err(format!(
                                "Failed to read QRScannerPlugin class object: {error:?}"
                            )));
                        }
                    },
                    Err(error) => {
                        return Some(Err(format!(
                            "Failed to load com.oo.QRScannerPlugin: {error:?}"
                        )));
                    }
                };
                let instance = match env.new_object(
                    &plugin_class,
                    "(Landroid/app/Activity;)V",
                    &[JValue::Object(activity)],
                ) {
                    Ok(value) => value,
                    Err(error) => {
                        return Some(Err(format!(
                            "Failed to construct QRScannerPlugin: {error:?}"
                        )));
                    }
                };
                let global = match env.new_global_ref(&instance) {
                    Ok(value) => value,
                    Err(error) => {
                        return Some(Err(format!(
                            "Failed to create QRScannerPlugin global ref: {error:?}"
                        )));
                    }
                };
                Some(Ok(Self { inner: global }))
            });
            match inner_result {
                Some(result) => result,
                None => Err("Failed to get JNI environment".to_string()),
            }
        }
    }

    fn call_string_method(plugin: &QRScannerPlugin, method: &str) -> String {
        let result = with_activity(|mut env, _activity| {
            let value =
                match env.call_method(plugin.inner.as_obj(), method, "()Ljava/lang/String;", &[]) {
                    Ok(value) => value,
                    Err(error) => {
                        return Some(Err(format!(
                            "Failed to call QRScannerPlugin.{method}(): {error:?}"
                        )));
                    }
                };
            let object = match value.l() {
                Ok(value) => value,
                Err(error) => {
                    return Some(Err(format!(
                        "Failed to read QRScannerPlugin.{method}() result: {error:?}"
                    )));
                }
            };
            if object.is_null() {
                return Some(Ok(String::new()));
            }
            let string = JString::from(object);
            match env.get_string(&string) {
                Ok(value) => Some(Ok(value.into())),
                Err(error) => Some(Err(format!(
                    "Failed to decode QRScannerPlugin.{method}() string: {error:?}"
                ))),
            }
        });
        match result {
            Some(Ok(value)) => value,
            Some(Err(_)) | None => String::new(),
        }
    }

    pub fn plugin_can_scan(plugin: &QRScannerPlugin) -> bool {
        call_string_method(plugin, "canScan").eq_ignore_ascii_case("true")
    }

    pub fn plugin_scan(plugin: &QRScannerPlugin) -> String {
        call_string_method(plugin, "scan")
    }
}

#[cfg(target_os = "android")]
pub(super) use android_impl::QRScannerPlugin;

pub(super) fn plugin_can_scan(plugin: &QRScannerPlugin) -> bool {
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    {
        parse_ffi_bool_result(canScan(plugin))
    }
    #[cfg(target_os = "android")]
    {
        android_impl::plugin_can_scan(plugin)
    }
}

pub(super) fn plugin_scan(plugin: &QRScannerPlugin) -> String {
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    {
        normalize_ffi_result_string(scanSync(plugin))
    }
    #[cfg(target_os = "android")]
    {
        android_impl::plugin_scan(plugin)
    }
}
