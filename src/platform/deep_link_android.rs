use manganis::{
    android::with_activity,
    jni::objects::{GlobalRef, JClass, JString, JValue},
};

pub struct DeepLinkPlugin {
    inner: GlobalRef,
}

impl DeepLinkPlugin {
    pub fn new() -> Result<Self, String> {
        let inner_result = with_activity(|mut env, activity| {
            let class_loader =
                match env.call_method(activity, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
                {
                    Ok(value) => match value.l() {
                        Ok(loader) => loader,
                        Err(error) => {
                            return Some(Err(format!(
                                "Failed to get Activity class loader: {error:?}"
                            )));
                        }
                    },
                    Err(error) => {
                        return Some(Err(format!(
                            "Failed to call Activity.getClassLoader(): {error:?}"
                        )));
                    }
                };
            let class_name = match env.new_string("com.oo.DeepLinkPlugin") {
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
                            "Failed to read DeepLinkPlugin class object: {error:?}"
                        )));
                    }
                },
                Err(error) => {
                    return Some(Err(format!(
                        "Failed to load com.oo.DeepLinkPlugin: {error:?}"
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
                        "Failed to construct DeepLinkPlugin: {error:?}"
                    )));
                }
            };
            let global = match env.new_global_ref(&instance) {
                Ok(value) => value,
                Err(error) => {
                    return Some(Err(format!(
                        "Failed to create DeepLinkPlugin global ref: {error:?}"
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

pub fn pendingUrl(this: &DeepLinkPlugin) -> String {
    let result = with_activity(|mut env, _activity| {
        let value = match env.call_method(
            this.inner.as_obj(),
            "pendingUrl",
            "()Ljava/lang/String;",
            &[],
        ) {
            Ok(value) => value,
            Err(error) => {
                return Some(Err(format!(
                    "Failed to call DeepLinkPlugin.pendingUrl(): {error:?}"
                )));
            }
        };
        let object = match value.l() {
            Ok(value) => value,
            Err(error) => {
                return Some(Err(format!(
                    "Failed to read DeepLinkPlugin.pendingUrl() result: {error:?}"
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
                "Failed to decode DeepLinkPlugin.pendingUrl() string: {error:?}"
            ))),
        }
    });
    match result {
        Some(Ok(value)) => value,
        Some(Err(_)) | None => String::new(),
    }
}
