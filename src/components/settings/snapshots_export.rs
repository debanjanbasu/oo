//! Export backup section — one-tap encrypted backup download.

use crate::{
    chat::{contact::ContactList, conversation::ConversationIndex},
    models::totp::TotpTokenList,
    platform::share::download_bytes,
    storage::{
        background_errors::report_nonfatal,
        backup::{self, BackupSection},
    },
    user::{ctx::UserCtx, session_crypto::get_session_dht_secret},
};
use dioxus::prelude::*;

use super::{build_identity_section, load_and_pack};

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExportMode {
    Full,
    Totp,
    Contacts,
    Conversations,
}

/// Export backup section — one-tap encrypted backup download.
#[component]
pub(super) fn ExportSection(
    mut exporting: Signal<bool>,
    mut export_error: Signal<Option<String>>,
) -> Element {
    let do_export = move |mode: ExportMode| async move {
        if exporting() {
            return;
        }
        exporting.set(true);
        export_error.set(None);

        let result: Result<(), String> = async {
            let ctx = UserCtx::try_current().ok_or_else(|| "No active session".to_string())?;
            let secret = get_session_dht_secret(&ctx.username)
                .ok_or_else(|| "Session secret unavailable".to_string())?;
            let key = ctx.storage_key();

            let mut sections = Vec::new();
            let filename;

            match mode {
                ExportMode::Full => {
                    let identity_data = build_identity_section(&ctx)
                        .map_err(|e| format!("Failed to build identity section: {e}"))?;
                    sections.push(BackupSection {
                        model_id: backup::IDENTITY_SECTION_ID,
                        data: identity_data,
                    });

                    sections.push(load_and_pack::<TotpTokenList>(key).await?);
                    sections.push(load_and_pack::<ContactList>(key).await?);
                    sections.push(load_and_pack::<ConversationIndex>(key).await?);

                    filename = "oo-backup.oobk";
                }
                ExportMode::Totp => {
                    sections.push(load_and_pack::<TotpTokenList>(key).await?);
                    filename = "oo-totp.oobk";
                }
                ExportMode::Contacts => {
                    sections.push(load_and_pack::<ContactList>(key).await?);
                    filename = "oo-contacts.oobk";
                }
                ExportMode::Conversations => {
                    sections.push(load_and_pack::<ConversationIndex>(key).await?);
                    filename = "oo-chats.oobk";
                }
            }

            let bytes = backup::export_backup(&secret, sections)
                .await
                .map_err(|e| e.to_string())?;

            download_bytes(&bytes, filename, "application/octet-stream");
            Ok(())
        }
        .await;

        exporting.set(false);
        if let Err(msg) = result {
            report_nonfatal("settings.backup", "Export failed", &msg);
            export_error.set(Some(msg));
        }
    };

    rsx! {
        ul { class: "list bg-base-200 rounded-box shadow-md text-[0.75rem]",
            li { class: "list-row",
                div { class: "flex-1",
                    div { class: "font-medium", "Export" }
                    div {
                        "Encrypted with your account password. Requires it to restore on another device."
                    }
                }
            }
            if let Some(ref err) = export_error() {
                li { class: "list-row",
                    p { class: "text-error text-xs w-full", "{err}" }
                }
            }
            li { class: "list-row",
                button {
                    class: "btn btn-sm btn-secondary btn-block",
                    disabled: exporting(),
                    onclick: move |_| do_export(ExportMode::Full),
                    if exporting() {
                        span { class: "loading loading-spinner loading-xs" }
                    } else {
                        span {
                            class: "icon-[line-md--download-loop]",
                            "aria-hidden": "true",
                        }
                    }
                    "Export Full Backup"
                }
            }
            li { class: "list-row",
                div { class: "flex flex-wrap gap-2 w-full",
                    button {
                        class: "btn btn-xs btn-outline flex-1",
                        disabled: exporting(),
                        onclick: move |_| do_export(ExportMode::Totp),
                        "TOTP only"
                    }
                    button {
                        class: "btn btn-xs btn-outline flex-1",
                        disabled: exporting(),
                        onclick: move |_| do_export(ExportMode::Contacts),
                        "Contacts only"
                    }
                    button {
                        class: "btn btn-xs btn-outline flex-1",
                        disabled: exporting(),
                        onclick: move |_| do_export(ExportMode::Conversations),
                        "Chats only"
                    }
                }
            }
        }
    }
}
