use manganis::jni::objects::GlobalRef;

use crate::platform::android_plugin::{call_string_no_args, load_activity_plugin};

pub struct DeepLinkPlugin {
    inner: GlobalRef,
}

impl DeepLinkPlugin {
    pub fn new() -> Result<Self, String> {
        load_activity_plugin("com.oo.DeepLinkPlugin", "DeepLinkPlugin").map(|inner| Self { inner })
    }
}

pub fn pendingUrl(this: &DeepLinkPlugin) -> String {
    call_string_no_args(&this.inner, "DeepLinkPlugin", "pendingUrl").unwrap_or_default()
}
