use manganis::{
    android::with_activity,
    jni::objects::{GlobalRef, JClass, JString, JValue},
};

fn decode_string_result(
    env: &mut manganis::jni::JNIEnv<'_>,
    value: manganis::jni::objects::JValueOwned<'_>,
    plugin_label: &str,
    method: &str,
) -> Result<String, String> {
    let object = value
        .l()
        .map_err(|error| format!("Failed to read {plugin_label}.{method}() result: {error:?}"))?;
    if object.is_null() {
        return Ok(String::new());
    }
    let string = JString::from(object);
    env.get_string(&string)
        .map(Into::into)
        .map_err(|error| format!("Failed to decode {plugin_label}.{method}() string: {error:?}"))
}

pub fn load_activity_plugin(class_name: &str, plugin_label: &str) -> Result<GlobalRef, String> {
    let inner_result = with_activity(|mut env, activity| {
        let class_loader =
            match env.call_method(activity, "getClassLoader", "()Ljava/lang/ClassLoader;", &[]) {
                Ok(value) => match value.l() {
                    Ok(loader) => loader,
                    Err(error) => {
                        return Some(Err(format!(
                            "Failed to read Activity class loader for {plugin_label}: {error:?}"
                        )));
                    }
                },
                Err(error) => {
                    return Some(Err(format!(
                        "Failed to call Activity.getClassLoader() for {plugin_label}: {error:?}"
                    )));
                }
            };
        let class_name = match env.new_string(class_name) {
            Ok(value) => value,
            Err(error) => {
                return Some(Err(format!(
                    "Failed to create class name string for {plugin_label}: {error:?}"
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
                        "Failed to read class object for {plugin_label}: {error:?}"
                    )));
                }
            },
            Err(error) => {
                return Some(Err(format!(
                    "Failed to load {plugin_label} class {class_name:?}: {error:?}"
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
                    "Failed to construct {plugin_label}: {error:?}"
                )));
            }
        };
        let global = match env.new_global_ref(&instance) {
            Ok(value) => value,
            Err(error) => {
                return Some(Err(format!(
                    "Failed to create {plugin_label} global ref: {error:?}"
                )));
            }
        };
        Some(Ok(global))
    });

    match inner_result {
        Some(result) => result,
        None => Err("Failed to get JNI environment".to_string()),
    }
}

pub fn call_string_no_args(
    plugin: &GlobalRef,
    plugin_label: &str,
    method: &str,
) -> Result<String, String> {
    let result = with_activity(|mut env, _activity| {
        let value = match env.call_method(plugin.as_obj(), method, "()Ljava/lang/String;", &[]) {
            Ok(value) => value,
            Err(error) => {
                return Some(Err(format!(
                    "Failed to call {plugin_label}.{method}(): {error:?}"
                )));
            }
        };
        Some(decode_string_result(&mut env, value, plugin_label, method))
    });

    match result {
        Some(result) => result,
        None => Err("Failed to get JNI environment".to_string()),
    }
}

pub fn call_string_with_str_arg(
    plugin: &GlobalRef,
    plugin_label: &str,
    method: &str,
    arg: &str,
) -> Result<String, String> {
    let result = with_activity(|mut env, _activity| {
        let arg = match env.new_string(arg) {
            Ok(value) => value,
            Err(error) => {
                return Some(Err(format!(
                    "Failed to create {plugin_label}.{method}() argument string: {error:?}"
                )));
            }
        };
        let value = match env.call_method(
            plugin.as_obj(),
            method,
            "(Ljava/lang/String;)Ljava/lang/String;",
            &[JValue::Object(&arg)],
        ) {
            Ok(value) => value,
            Err(error) => {
                return Some(Err(format!(
                    "Failed to call {plugin_label}.{method}(): {error:?}"
                )));
            }
        };
        Some(decode_string_result(&mut env, value, plugin_label, method))
    });

    match result {
        Some(result) => result,
        None => Err("Failed to get JNI environment".to_string()),
    }
}
