//! Platform-specific Veilid configuration helpers.

pub fn get_base_dir() -> String {
    #[cfg(target_arch = "wasm32")]
    return ".veilid".to_string();

    #[cfg(not(target_arch = "wasm32"))]
    {
        #[cfg(any(target_os = "ios", target_os = "android"))]
        {
            return std::env::var("HOME")
                .map(|h| format!("{}/Documents/.veilid", h))
                .unwrap_or_else(|_| "./.veilid".to_string());
        }

        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        {
            let project_name = "com.oo";
            #[cfg(target_os = "macos")]
            {
                return std::env::var("APPDATA")
                    .or_else(|_| std::env::var("XDG_DATA_HOME"))
                    .or_else(|_| std::env::var("HOME"))
                    .map_or_else(
                        |_| "./.veilid".to_string(),
                        |p| format!("{p}/Library/Application Support/{project_name}/.veilid"),
                    );
            }
            #[cfg(not(target_os = "macos"))]
            {
                return std::env::var("APPDATA")
                    .or_else(|_| std::env::var("XDG_DATA_HOME"))
                    .or_else(|_| std::env::var("HOME"))
                    .map_or_else(
                        |_| "./.veilid".to_string(),
                        |p| format!("{p}/.local/share/{project_name}/.veilid"),
                    );
            }
        }
    }
}
