//! Platform-specific Veilid configuration helpers.

#[cfg(target_os = "android")]
use manganis::{android::with_activity, jni::objects::JString};
#[cfg(target_os = "android")]
use std::path::Path;
#[cfg(not(target_arch = "wasm32"))]
use std::{env, path::PathBuf};

#[cfg(not(target_arch = "wasm32"))]
use crate::config::app::APP_ID;
use crate::config::app::VEILID_SUBDIR;

pub fn get_base_dir() -> String {
    #[cfg(target_arch = "wasm32")]
    return VEILID_SUBDIR.to_string();

    #[cfg(not(target_arch = "wasm32"))]
    return resolve_base_dir().to_string_lossy().into_owned();
}

#[cfg(not(target_arch = "wasm32"))]
fn resolve_base_dir() -> PathBuf {
    #[cfg(target_os = "ios")]
    {
        return env::var_os("CFFIXED_USER_HOME")
            .map(PathBuf::from)
            .or_else(|| env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("/private/var/mobile"))
            .join("Library")
            .join("Application Support")
            .join(APP_ID)
            .join(VEILID_SUBDIR);
    }

    #[cfg(target_os = "android")]
    {
        return android_runtime_files_dir().join(VEILID_SUBDIR);
    }

    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        #[cfg(target_os = "macos")]
        {
            env::var_os("XDG_DATA_HOME")
                .or_else(|| env::var_os("HOME"))
                .map_or_else(
                    || PathBuf::from(format!("./{VEILID_SUBDIR}")),
                    |path| {
                        PathBuf::from(path)
                            .join("Library")
                            .join("Application Support")
                            .join(APP_ID)
                            .join(VEILID_SUBDIR)
                    },
                )
        }

        #[cfg(target_os = "windows")]
        {
            return env::var_os("APPDATA")
                .or_else(|| env::var_os("LOCALAPPDATA"))
                .map_or_else(
                    || PathBuf::from(format!("./{VEILID_SUBDIR}")),
                    |path| PathBuf::from(path).join(APP_ID).join(VEILID_SUBDIR),
                );
        }

        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            return env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .or_else(|| {
                    env::var_os("HOME")
                        .map(PathBuf::from)
                        .map(|home| home.join(".local").join("share"))
                })
                .map_or_else(
                    || PathBuf::from(format!("./{VEILID_SUBDIR}")),
                    |path| path.join(APP_ID).join(VEILID_SUBDIR),
                );
        }
    }
}

#[cfg(target_os = "android")]
fn android_runtime_files_dir() -> PathBuf {
    with_activity(|mut env, activity| {
        let files_dir = env
            .call_method(activity, "getFilesDir", "()Ljava/io/File;", &[])
            .ok()?
            .l()
            .ok()?;
        let path = env
            .call_method(&files_dir, "getAbsolutePath", "()Ljava/lang/String;", &[])
            .ok()?
            .l()
            .ok()?;
        let path = JString::from(path);
        let path: String = env.get_string(&path).ok()?.into();
        Some(PathBuf::from(path))
    })
    .or_else(|| {
        env::var_os("HOME")
            .map(PathBuf::from)
            .and_then(|path| android_app_files_dir(&path))
    })
    .or_else(|| {
        env::current_dir()
            .ok()
            .and_then(|path| android_app_files_dir(&path))
    })
    .unwrap_or_else(|| PathBuf::from(".").join(APP_ID).join("files"))
}

#[cfg(target_os = "android")]
fn android_app_files_dir(path: &Path) -> Option<PathBuf> {
    let package = path
        .ancestors()
        .find(|candidate| candidate.file_name().is_some_and(|name| name == APP_ID))?;
    path.ancestors()
        .find(|candidate| {
            candidate.file_name().is_some_and(|name| name == "files")
                && candidate.starts_with(package)
        })
        .map(Path::to_path_buf)
        .or_else(|| Some(package.join("files")))
}
