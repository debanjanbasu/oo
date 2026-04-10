//! Platform-specific Veilid configuration helpers.

#[cfg(not(target_arch = "wasm32"))]
use std::env;

pub fn get_base_dir() -> String {
    #[cfg(target_arch = "wasm32")]
    return ".veilid".to_string();

    #[cfg(not(target_arch = "wasm32"))]
    {
        #[cfg(any(target_os = "ios", target_os = "android"))]
        {
            env::var("HOME")
                .map(|h| format!("{}/Documents/.veilid", h))
                .unwrap_or_else(|_| "./.veilid".to_string())
        }

        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        {
            let project_name = "com.oo";
            #[cfg(target_os = "macos")]
            {
                // APPDATA is checked first for cross-platform portability (e.g. CI or
                // Wine-like environments), then XDG_DATA_HOME for users who override
                // the default, and finally HOME as the standard macOS fallback.
                env::var("APPDATA")
                    .or_else(|_| env::var("XDG_DATA_HOME"))
                    .or_else(|_| env::var("HOME"))
                    .map_or_else(
                        |_| "./.veilid".to_string(),
                        |p| format!("{p}/Library/Application Support/{project_name}/.veilid"),
                    )
            }
            #[cfg(not(target_os = "macos"))]
            {
                env::var("APPDATA")
                    .or_else(|_| env::var("XDG_DATA_HOME"))
                    .or_else(|_| env::var("HOME"))
                    .map_or_else(
                        |_| "./.veilid".to_string(),
                        |p| format!("{p}/.local/share/{project_name}/.veilid"),
                    )
            }
        }
    }
}
