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

use manganis::{
    android::with_activity,
    jni::objects::{GlobalRef, JClass, JString, JValue},
};

pub struct BiometricPlugin {
    inner: GlobalRef,
}

impl BiometricPlugin {
    pub fn new() -> Result<Self, String> {
        let inner_result = with_activity(|mut env, activity| {
            let class_loader =
                match env.call_method(activity, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
                {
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
            let class_name = match env.new_string("com.oo.BiometricPlugin") {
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
                            "Failed to read BiometricPlugin class object: {error:?}"
                        )));
                    }
                },
                Err(error) => {
                    return Some(Err(format!(
                        "Failed to load com.oo.BiometricPlugin: {error:?}"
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
                        "Failed to construct BiometricPlugin: {error:?}"
                    )));
                }
            };
            let global = match env.new_global_ref(&instance) {
                Ok(value) => value,
                Err(error) => {
                    return Some(Err(format!(
                        "Failed to create BiometricPlugin global ref: {error:?}"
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

fn read_string_result(
    plugin: &BiometricPlugin,
    method: &str,
    signature: &str,
    args: &[JValue<'_, '_>],
) -> String {
    let result = with_activity(|mut env, _activity| {
        let value = match env.call_method(plugin.inner.as_obj(), method, signature, args) {
            Ok(value) => value,
            Err(error) => {
                return Some(Err(format!(
                    "Failed to call BiometricPlugin.{method}(): {error:?}"
                )));
            }
        };
        let object = match value.l() {
            Ok(value) => value,
            Err(error) => {
                return Some(Err(format!(
                    "Failed to read BiometricPlugin.{method}() result: {error:?}"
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
                "Failed to decode BiometricPlugin.{method}() string: {error:?}"
            ))),
        }
    });
    match result {
        Some(Ok(value)) => value,
        Some(Err(_)) | None => String::new(),
    }
}

pub fn canCheck(plugin: &BiometricPlugin) -> String {
    read_string_result(plugin, "canCheck", "()Ljava/lang/String;", &[])
}

pub fn authenticate(plugin: &BiometricPlugin, reason: String) -> String {
    let result = with_activity(|mut env, _activity| {
        let reason = match env.new_string(reason.as_str()) {
            Ok(value) => value,
            Err(error) => {
                return Some(Err(format!(
                    "Failed to create biometric reason string: {error:?}"
                )));
            }
        };
        let value = match env.call_method(
            plugin.inner.as_obj(),
            "authenticate",
            "(Ljava/lang/String;)Ljava/lang/String;",
            &[JValue::Object(&reason)],
        ) {
            Ok(value) => value,
            Err(error) => {
                return Some(Err(format!(
                    "Failed to call BiometricPlugin.authenticate(): {error:?}"
                )));
            }
        };
        let object = match value.l() {
            Ok(value) => value,
            Err(error) => {
                return Some(Err(format!(
                    "Failed to read BiometricPlugin.authenticate() result: {error:?}"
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
                "Failed to decode BiometricPlugin.authenticate() string: {error:?}"
            ))),
        }
    });
    match result {
        Some(Ok(value)) => value,
        Some(Err(_)) | None => String::new(),
    }
}
