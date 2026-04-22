use tokio::sync::Notify;

static ACTIVITY_NOTIFY: Notify = Notify::const_new();

pub fn notify_activity_changed() {
    ACTIVITY_NOTIFY.notify_waiters();
}

pub async fn wait_activity_change() {
    ACTIVITY_NOTIFY.notified().await;
}

#[cfg(any(target_os = "ios", target_os = "macos"))]
#[unsafe(no_mangle)]
pub extern "C" fn oo_notify_app_activity_changed() {
    notify_activity_changed();
}

#[cfg(any(target_os = "ios", target_os = "macos"))]
#[unsafe(no_mangle)]
pub extern "C" fn oo_notify_deep_link_changed() {
    notify_activity_changed();
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
#[allow(non_snake_case)]
pub extern "system" fn Java_dev_dioxus_main_MainActivity_notifyAppActivityChanged(
    _env: jni::EnvUnowned,
    _activity: jni::objects::JObject,
) {
    notify_activity_changed();
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
#[allow(non_snake_case)]
pub extern "system" fn Java_dev_dioxus_main_MainActivity_notifyDeepLinkChanged(
    _env: jni::EnvUnowned,
    _activity: jni::objects::JObject,
) {
    notify_activity_changed();
}
