//! Platform-specific Veilid configuration helpers.

#[cfg(not(target_arch = "wasm32"))]
use std::env;

use crate::config::app::{APP_ID, VEILID_SUBDIR};

pub fn get_base_dir() -> String {
    #[cfg(target_arch = "wasm32")]
    return VEILID_SUBDIR.to_string();

    #[cfg(not(target_arch = "wasm32"))]
    {
        #[cfg(any(target_os = "ios", target_os = "android"))]
        {
            env::var("HOME")
                .map(|h| format!("{h}/Documents/{VEILID_SUBDIR}"))
                .unwrap_or_else(|_| format!("./{VEILID_SUBDIR}"))
        }

        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        {
            #[cfg(target_os = "macos")]
            {
                env::var("XDG_DATA_HOME")
                    .or_else(|_| env::var("HOME"))
                    .map_or_else(
                        |_| format!("./{VEILID_SUBDIR}"),
                        |p| format!("{p}/Library/Application Support/{APP_ID}/{VEILID_SUBDIR}"),
                    )
            }
            #[cfg(target_os = "windows")]
            {
                // Windows: use APPDATA (always set, e.g. C:\Users\X\AppData\Roaming)
                // or LOCALAPPDATA as fallback.
                env::var("APPDATA")
                    .or_else(|_| env::var("LOCALAPPDATA"))
                    .map_or_else(
                        |_| format!("./{VEILID_SUBDIR}"),
                        |p| format!("{p}/{APP_ID}/{VEILID_SUBDIR}"),
                    )
            }
            #[cfg(not(any(target_os = "macos", target_os = "windows")))]
            {
                // Linux and other Unix: XDG_DATA_HOME or $HOME/.local/share
                env::var("XDG_DATA_HOME")
                    .or_else(|_| {
                        env::var("HOME").map(|h| format!("{h}/.local/share"))
                    })
                    .map_or_else(
                        |_| format!("./{VEILID_SUBDIR}"),
                        |p| format!("{p}/{APP_ID}/{VEILID_SUBDIR}"),
                    )
            }
        }
    }
}
