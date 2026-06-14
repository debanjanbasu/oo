//! Import/restore components — file picker, password modal, merge/replace modal.

use crate::{
    chat::{contact::ContactList, conversation::ConversationIndex},
    helpers::spawn,
    models::totp::TotpTokenList,
    storage::{
        automerge::reconcile_to_automerge,
        background_errors::report_nonfatal,
        backup::{self},
        store_trait::{CrdtModel, merge_remote_into_local, save_local},
    },
    user::{ctx::UserCtx, mutate_user},
};
use anyhow::Result;
use bytes::Bytes;
use dioxus::prelude::*;
use std::str::from_utf8;

use super::BackupSections;

// ────────────────────────────────────────────────────────────────────────────
// Types
// ────────────────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq)]
enum RestoreMode {
    Replace,
    Merge,
}

// ────────────────────────────────────────────────────────────────────────────
// Helpers
// ────────────────────────────────────────────────────────────────────────────

/// Restore a single model section from backup bytes.
///
/// - `Replace`: overwrite local data entirely.
/// - `Merge`: CRDT merge via automerge (additive).
async fn restore_section<T: CrdtModel>(key: &[u8], data: &[u8], mode: RestoreMode) -> Result<()> {
    let (value, _version) = T::unpack(data)?;
    match mode {
        RestoreMode::Replace => {
            save_local(key, &value).await?;
        }
        RestoreMode::Merge => {
            let remote_automerge = reconcile_to_automerge(None, &value)
                .map_err(|e| anyhow::anyhow!("Failed to reconcile for merge: {e}"))?;
            let account_id = from_utf8(key)?;
            merge_remote_into_local::<T>(account_id, &remote_automerge).await?;
        }
    }
    Ok(())
}

/// Restore identity keypair from a backup section.
async fn restore_identity(ctx: &UserCtx, data: &[u8], mode: RestoreMode) -> Result<()> {
    if mode == RestoreMode::Merge {
        return Ok(());
    }

    let backup::IdentityBackup { keypair_nonce, keypair_ciphertext, account_id, .. } =
        backup::IdentityBackup::decode(data)?;

    anyhow::ensure!(
        account_id == ctx.account_id.as_ref(),
        "Backup identity belongs to a different account ({} vs {})",
        account_id,
        ctx.account_id
    );

    mutate_user(&ctx.username, |user| {
        user.encrypted_keypair.nonce = keypair_nonce;
        user.encrypted_keypair.ciphertext = Bytes::from(keypair_ciphertext);
        Ok(())
    })
    .await?;

    Ok(())
}

// ────────────────────────────────────────────────────────────────────────────
// Components
// ────────────────────────────────────────────────────────────────────────────

/// Import/restore file picker section.
#[component]
pub(super) fn ImportSection(
    mut file_bytes: Signal<Option<Vec<u8>>>,
    mut password: Signal<String>,
    mut error: Signal<Option<String>>,
) -> Element {
    let on_import_file = move |e: Event<FormData>| {
        let files = e.files();
        spawn(async move {
            let Some(first) = files.first() else {
                return;
            };
            let Ok(bytes) = first.read_bytes().await else {
                error.set(Some("Failed to read the selected file".to_string()));
                return;
            };
            file_bytes.set(Some(bytes.to_vec()));
            password.set(String::new());
            error.set(None);
        });
    };

    let show_import = cfg!(target_arch = "wasm32")
        || cfg!(target_os = "macos")
        || cfg!(target_os = "linux")
        || cfg!(target_os = "windows");

    rsx! {
        ul { class: "list bg-base-200 rounded-box shadow-md text-[0.75rem]",
            li { class: "list-row",
                div { class: "flex-1",
                    div { class: "font-medium", "Restore" }
                    div {
                        "Import a backup file. You\u{2019}ll enter your password and choose to replace or merge."
                    }
                }
            }
            li { class: "list-row",
                if show_import {
                    label { class: "btn btn-sm btn-outline btn-block",
                        input {
                            r#type: "file",
                            accept: ".oobk",
                            class: "hidden",
                            onchange: on_import_file,
                        }
                        span {
                            class: "icon-[line-md--upload-loop]",
                            "aria-hidden": "true",
                        }
                        "Import Backup File"
                    }
                } else {
                    button {
                        class: "btn btn-sm btn-outline btn-block",
                        disabled: true,
                        span {
                            class: "icon-[line-md--upload-loop]",
                            "aria-hidden": "true",
                        }
                        "Import (not available on this device)"
                    }
                }
            }
        }
    }
}

/// Import password entry modal.
#[component]
pub(super) fn ImportPasswordModal(
    import_dialog_id: String,
    mut import_file_bytes: Signal<Option<Vec<u8>>>,
    mut import_password: Signal<String>,
    mut import_error: Signal<Option<String>>,
    mut importing: Signal<bool>,
    mut import_sections: Signal<Option<BackupSections>>,
) -> Element {
    use crate::components::shared::{ModalDialog, close_modal_dialog};

    if import_file_bytes().is_none() || import_sections().is_some() {
        return rsx! {};
    }

    let do_import_decrypt = move |_| async move {
        let password = import_password.read().clone();
        if password.is_empty() {
            import_error.set(Some("Password is required".to_string()));
            return;
        }
        let Some(ref file_bytes) = *import_file_bytes.read() else {
            import_error.set(Some("No file loaded".to_string()));
            return;
        };
        importing.set(true);
        import_error.set(None);

        match backup::import_backup(&password, file_bytes).await {
            Ok(sections) => {
                import_sections.set(Some(sections));
            }
            Err(e) => {
                let err_str = e.to_string();
                let msg = if err_str.contains("decrypt") || err_str.contains("AEAD") {
                    "Wrong password or corrupted file".to_string()
                } else {
                    format!("Import failed: {e}")
                };
                import_error.set(Some(msg));
            }
        }
        importing.set(false);
    };

    rsx! {
        ModalDialog {
            dialog_id: import_dialog_id.clone(),
            title: "Enter backup password",
            on_close: move |()| {
                import_file_bytes.set(None);
                import_error.set(None);
            },

            div { class: "space-y-3",
                label { class: "input input-sm w-full",
                    input {
                        r#type: "password",
                        placeholder: "Password used when exporting",
                        value: "{import_password}",
                        oninput: move |ev| import_password.set(ev.value()),
                    }
                }
                if let Some(ref err) = import_error() {
                    p { class: "text-error text-xs", "{err}" }
                }
            }
            div { class: "modal-action",
                button {
                    class: "btn btn-sm",
                    onclick: {
                        #[allow(clippy::redundant_clone)]
                        let dialog_id = import_dialog_id.clone();
                        move |_| {
                            close_modal_dialog(&dialog_id);
                            import_file_bytes.set(None);
                            import_error.set(None);
                        }
                    },
                    "Cancel"
                }
                button {
                    class: "btn btn-sm btn-primary",
                    disabled: importing() || import_password.read().is_empty(),
                    onclick: do_import_decrypt,
                    if importing() {
                        span { class: "loading loading-spinner loading-xs" }
                    }
                    "Decrypt"
                }
            }
        }
    }
}

/// Import merge/replace choice modal.
#[component]
pub(super) fn ImportMergeModal(
    import_merge_dialog_id: String,
    mut import_file_bytes: Signal<Option<Vec<u8>>>,
    mut import_error: Signal<Option<String>>,
    mut import_sections: Signal<Option<BackupSections>>,
    mut import_success: Signal<bool>,
    mut reload: Signal<u32>,
    mut import_password: Signal<String>,
) -> Element {
    use crate::components::shared::{ModalDialog, close_modal_dialog};

    if import_sections().is_none() {
        return rsx! {};
    }

    let apply_restore = move |mode: RestoreMode| {
        spawn(async move {
            let Some(ctx) = UserCtx::try_current() else {
                import_error.set(Some("No active session".to_string()));
                return;
            };
            let Some(sections) = import_sections.take() else {
                return;
            };
            let key = ctx.storage_key();
            let mut errors = Vec::new();

            for (model_id, data) in &sections {
                let result = match model_id.as_str() {
                    backup::IDENTITY_SECTION_ID => {
                        restore_identity(&ctx, data, mode).await
                    }
                    "totp" => restore_section::<TotpTokenList>(key, data, mode).await,
                    "contacts" => restore_section::<ContactList>(key, data, mode).await,
                    "conversations" => restore_section::<ConversationIndex>(key, data, mode).await,
                    other => {
                        errors.push(format!("Unknown section: {other}"));
                        continue;
                    }
                };
                if let Err(e) = result {
                    errors.push(format!("{model_id}: {e}"));
                }
            }

            if errors.is_empty() {
                import_success.set(true);
            } else {
                let msg = format!("Partial restore — {} error(s): {}", errors.len(), errors.join("; "));
                report_nonfatal("settings.backup", "Restore had errors", &msg);
                import_error.set(Some(msg));
            }

            import_file_bytes.set(None);
            import_password.set(String::new());
            reload.with_mut(|r| *r = r.wrapping_add(1));
        });
    };

    rsx! {
        ModalDialog {
            dialog_id: import_merge_dialog_id.clone(),
            title: "Restore backup",
            on_close: move |()| {
                import_sections.set(None);
                import_file_bytes.set(None);
            },

            div { class: "space-y-2",
                p { class: "text-sm", "How should the restored data be applied?" }
                div { class: "text-xs text-base-content/60 space-y-1",
                    p {
                        strong { "Replace" }
                        " — Overwrites current data entirely with the backup."
                    }
                    p {
                        strong { "Merge" }
                        " — Adds backup items that don\u{2019}t already exist."
                    }
                }
                if let Some(ref err) = import_error() {
                    p { class: "text-error text-xs", "{err}" }
                }
            }
            div { class: "modal-action flex gap-2",
                button {
                    class: "btn btn-sm",
                    onclick: {
                        #[allow(clippy::redundant_clone)]
                        let dialog_id = import_merge_dialog_id.clone();
                        move |_| {
                            close_modal_dialog(&dialog_id);
                            import_sections.set(None);
                            import_file_bytes.set(None);
                        }
                    },
                    "Cancel"
                }
                button {
                    class: "btn btn-sm btn-warning",
                    onclick: move |_| apply_restore(RestoreMode::Replace),
                    "Replace"
                }
                button {
                    class: "btn btn-sm btn-primary",
                    onclick: move |_| apply_restore(RestoreMode::Merge),
                    "Merge"
                }
            }
        }
    }
}
