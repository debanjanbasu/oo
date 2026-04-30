//! Data & Backups — export encrypted backups, restore on another device, and
//! manage automatic snapshot retention.
//!
//! Accessible from Account → Data & Backups.

use crate::{
    USER,
    chat::{contact::ContactList, conversation::ConversationIndex},
    components::shared::{ModalDialog, close_modal_dialog, use_modal_dialog_id},
    helpers::{async_utils::now_epoch_millis, spawn, time::format_local_ymdhm_from_millis},
    models::{app_state::AppState, totp::TotpTokenList},
    platform::share::download_bytes,
    storage::{
        automerge::reconcile_to_automerge,
        background_errors::report_nonfatal,
        backup::{self, BackupSection},
        snapshots::{self, RetentionPolicy},
        store_trait::{CrdtModel, load_local, merge_remote_into_local, save_local},
    },
    user::{ctx::UserCtx, mutate_user, session_crypto::get_session_dht_secret},
};
use anyhow::Result;
use bytes::Bytes;
use dioxus::prelude::*;

// ────────────────────────────────────────────────────────────────────────────
// Types
// ────────────────────────────────────────────────────────────────────────────

/// Returns a numeric rank for retention strictness (lower = stricter).
const fn retention_rank(p: RetentionPolicy) -> u8 {
    match p {
        RetentionPolicy::Days30 => 0,
        RetentionPolicy::Days90 => 1,
        RetentionPolicy::Forever => 2,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SnapshotTab {
    Totp,
    Contacts,
    Conversations,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExportMode {
    Full,
    Totp,
    Contacts,
    Conversations,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RestoreMode {
    Replace,
    Merge,
}

// ────────────────────────────────────────────────────────────────────────────
// Helpers
// ────────────────────────────────────────────────────────────────────────────

fn format_bytes(size: u32) -> String {
    if size < 1024 {
        format!("{size} B")
    } else {
        format!("{} KB", size / 1024)
    }
}

fn format_age(now: u64, timestamp: u64) -> String {
    let diff_ms = now.saturating_sub(timestamp);
    let hours = diff_ms / (1000 * 3600);
    if hours < 1 {
        "just now".to_string()
    } else if hours < 24 {
        format!("{hours}h ago")
    } else {
        let days = hours / 24;
        format!("{days}d ago")
    }
}

/// Persists the new policy, prunes snapshots, and refreshes the list.
fn apply_retention_policy(
    policy: RetentionPolicy,
    retention: &mut Signal<RetentionPolicy>,
    mut reload: Signal<u32>,
) {
    retention.set(policy);
    spawn(async move {
        let Some(ctx) = UserCtx::try_current() else {
            return;
        };
        let mut state = match load_local::<AppState>(ctx.storage_key()).await {
            Ok(s) => s,
            Err(e) => {
                report_nonfatal(
                    "settings.snapshots",
                    "Failed to load AppState for retention update",
                    e,
                );
                return;
            }
        };
        state.retention_policy = policy;
        crate::nonfatal!("settings.snapshots", "Failed to persist retention policy", state.persist_and_sync(&ctx).await);
        let key = ctx.storage_key();
        snapshots::apply_retention::<TotpTokenList>(key, policy).await;
        snapshots::apply_retention::<ContactList>(key, policy).await;
        snapshots::apply_retention::<ConversationIndex>(key, policy).await;
        snapshots::apply_retention::<AppState>(key, policy).await;
        reload.with_mut(|r| *r = r.wrapping_add(1));
    });
}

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
            let account_id = std::str::from_utf8(key)?;
            merge_remote_into_local::<T>(account_id, &remote_automerge).await?;
        }
    }
    Ok(())
}

/// Build the identity backup section from the current session's User record.
fn build_identity_section(ctx: &UserCtx) -> Result<Vec<u8>> {
    let user = USER.with(Clone::clone);
    let user = user.ok_or_else(|| anyhow::anyhow!("No user in session"))?;

    anyhow::ensure!(
        !user.keypair_encrypted().is_empty(),
        "Encrypted keypair not available — user may not be fully authenticated"
    );

    let identity = backup::IdentityBackup {
        username: ctx.username.to_string(),
        dht_key: ctx.dht_key.to_string(),
        account_id: ctx.account_id.to_string(),
        keypair_nonce: user.nonce().try_into()
            .map_err(|_| anyhow::anyhow!("Invalid keypair nonce length"))?,
        keypair_ciphertext: user.keypair_encrypted().to_vec(),
    };
    Ok(identity.encode())
}

/// Restore identity keypair from a backup section.
async fn restore_identity(ctx: &UserCtx, data: &[u8], mode: RestoreMode) -> Result<()> {
    if mode == RestoreMode::Merge {
        return Ok(());
    }

    let backup_identity = backup::IdentityBackup::decode(data)?;

    anyhow::ensure!(
        backup_identity.account_id == ctx.account_id.as_ref(),
        "Backup identity belongs to a different account ({} vs {})",
        backup_identity.account_id,
        ctx.account_id
    );

    mutate_user(&ctx.username, |user| {
        user.encrypted_keypair.nonce = backup_identity.keypair_nonce;
        user.encrypted_keypair.ciphertext = Bytes::from(backup_identity.keypair_ciphertext.clone());
        Ok(())
    })
    .await?;

    Ok(())
}

// ────────────────────────────────────────────────────────────────────────────
// Root component
// ────────────────────────────────────────────────────────────────────────────

/// Data & Backups page — export, restore, and snapshot management.
#[component]
pub fn Snapshots() -> Element {
    let retention_dialog_id = use_modal_dialog_id("snapshot-retention-dialog");
    let active_tab = use_signal(|| SnapshotTab::Totp);
    let mut retention = use_signal(RetentionPolicy::default);
    let reload = use_signal(|| 0u32);
    let pending_policy = use_signal(|| None::<RetentionPolicy>);

    // Export state
    let export_error = use_signal(|| None::<String>);
    let exporting = use_signal(|| false);

    // Import state
    let import_dialog_id = use_modal_dialog_id("backup-import-dialog");
    let import_merge_dialog_id = use_modal_dialog_id("backup-merge-dialog");
    let mut import_file_bytes = use_signal(|| None::<Vec<u8>>);
    let import_password = use_signal(String::new);
    let import_error = use_signal(|| None::<String>);
    let importing = use_signal(|| false);
    let mut import_sections = use_signal(|| None::<BackupSections>);
    let mut import_success = use_signal(|| false);

    use_resource(move || async move {
        let Some(ctx) = UserCtx::try_current() else {
            return;
        };
        match load_local::<AppState>(ctx.storage_key()).await {
            Ok(state) => retention.set(state.retention_policy),
            Err(e) => report_nonfatal("settings.snapshots", "Failed to load retention policy", e),
        }
    });

    // Close modals on successful import.
    let import_dialog_id_for_effect = import_dialog_id.clone();
    let import_merge_dialog_id_for_effect = import_merge_dialog_id.clone();
    use_effect(move || {
        if import_success() {
            close_modal_dialog(&import_dialog_id_for_effect);
            close_modal_dialog(&import_merge_dialog_id_for_effect);
            import_file_bytes.set(None);
            import_sections.set(None);
            import_success.set(false);
        }
    });

    rsx! {
        div { class: "mx-auto max-w-sm p-4 pb-20 space-y-6",
            // ── Header ──
            ul { class: "list bg-base-200 rounded-box shadow-md text-[0.75rem]",
                li { class: "list-row",
                    span {
                        class: "icon-[line-md--cloud-down-twotone]",
                        "aria-hidden": "true",
                    }
                    div {
                        div { "Data & Backups" }
                        div { "Transfer your data between devices or keep an offline copy." }
                    }
                }
            }

            ExportSection { exporting, export_error }
            ImportSection { file_bytes: import_file_bytes, password: import_password, error: import_error }

            SnapshotHistory {
                active_tab,
                retention,
                reload,
                pending_policy,
            }
        }

        RetentionConfirmModal {
            retention_dialog_id,
            pending_policy,
            retention,
            reload,
        }

        ImportPasswordModal {
            import_dialog_id,
            import_file_bytes,
            import_password,
            import_error,
            importing,
            import_sections,
        }

        ImportMergeModal {
            import_merge_dialog_id,
            import_file_bytes,
            import_error,
            import_sections,
            import_success,
            reload,
            import_password,
        }
    }
}

// ────────────────────────────────────────────────────────────────────────────
// Sub-components
// ────────────────────────────────────────────────────────────────────────────

/// Export backup section — one-tap encrypted backup download.
#[component]
fn ExportSection(mut exporting: Signal<bool>, mut export_error: Signal<Option<String>>) -> Element {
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

                    let totp = load_local::<TotpTokenList>(key).await.map_err(|e| e.to_string())?;
                    sections.push(BackupSection { model_id: TotpTokenList::ID, data: totp.pack().map_err(|e| e.to_string())? });

                    let contacts = load_local::<ContactList>(key).await.map_err(|e| e.to_string())?;
                    sections.push(BackupSection { model_id: ContactList::ID, data: contacts.pack().map_err(|e| e.to_string())? });

                    let convos = load_local::<ConversationIndex>(key).await.map_err(|e| e.to_string())?;
                    sections.push(BackupSection { model_id: ConversationIndex::ID, data: convos.pack().map_err(|e| e.to_string())? });

                    filename = "oo-backup.oobk";
                }
                ExportMode::Totp => {
                    let v = load_local::<TotpTokenList>(key).await.map_err(|e| e.to_string())?;
                    sections.push(BackupSection { model_id: TotpTokenList::ID, data: v.pack().map_err(|e| e.to_string())? });
                    filename = "oo-totp.oobk";
                }
                ExportMode::Contacts => {
                    let v = load_local::<ContactList>(key).await.map_err(|e| e.to_string())?;
                    sections.push(BackupSection { model_id: ContactList::ID, data: v.pack().map_err(|e| e.to_string())? });
                    filename = "oo-contacts.oobk";
                }
                ExportMode::Conversations => {
                    let v = load_local::<ConversationIndex>(key).await.map_err(|e| e.to_string())?;
                    sections.push(BackupSection { model_id: ConversationIndex::ID, data: v.pack().map_err(|e| e.to_string())? });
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
                    div { "Encrypted with your account password. Requires it to restore on another device." }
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

/// Decrypted backup sections awaiting merge/replace decision.
type BackupSections = Vec<(String, Vec<u8>)>;

/// Import/restore file picker section.
#[component]
fn ImportSection(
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
                    div { "Import a backup file. You\u{2019}ll enter your password and choose to replace or merge." }
                }
            }
            li { class: "list-row",
                if show_import {
                    label {
                        class: "btn btn-sm btn-outline btn-block",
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

/// Collapsible snapshot history with tabs, retention selector, and manual snapshot.
#[component]
fn SnapshotHistory(
    mut active_tab: Signal<SnapshotTab>,
    mut retention: Signal<RetentionPolicy>,
    mut reload: Signal<u32>,
    mut pending_policy: Signal<Option<RetentionPolicy>>,
) -> Element {
    let mut create_error = use_signal(|| None::<String>);
    let mut creating = use_signal(|| false);

    let entries = use_resource(move || {
        let tab = active_tab();
        reload();
        async move {
            let Some(ctx) = UserCtx::try_current() else {
                return Vec::new();
            };
            let result = match tab {
                SnapshotTab::Totp => {
                    snapshots::list_snapshots::<TotpTokenList>(ctx.storage_key()).await
                }
                SnapshotTab::Contacts => {
                    snapshots::list_snapshots::<ContactList>(ctx.storage_key()).await
                }
                SnapshotTab::Conversations => {
                    snapshots::list_snapshots::<ConversationIndex>(ctx.storage_key()).await
                }
            };
            result.unwrap_or_default()
        }
    });

    let create_snapshot = move |_| async move {
        if creating() {
            return;
        }
        creating.set(true);
        create_error.set(None);

        let result: Result<(), String> = async {
            let ctx = UserCtx::try_current().ok_or_else(|| "No active session".to_string())?;
            let key = ctx.storage_key();
            match active_tab() {
                SnapshotTab::Totp => {
                    let v = load_local::<TotpTokenList>(key)
                        .await
                        .map_err(|e| format!("Failed to load TOTP data: {e}"))?;
                    snapshots::create_manual_snapshot::<TotpTokenList>(key, &v)
                        .await
                        .map_err(|e| format!("Failed to create snapshot: {e}"))?;
                }
                SnapshotTab::Contacts => {
                    let v = load_local::<ContactList>(key)
                        .await
                        .map_err(|e| format!("Failed to load contacts: {e}"))?;
                    snapshots::create_manual_snapshot::<ContactList>(key, &v)
                        .await
                        .map_err(|e| format!("Failed to create snapshot: {e}"))?;
                }
                SnapshotTab::Conversations => {
                    let v = load_local::<ConversationIndex>(key)
                        .await
                        .map_err(|e| format!("Failed to load conversations: {e}"))?;
                    snapshots::create_manual_snapshot::<ConversationIndex>(key, &v)
                        .await
                        .map_err(|e| format!("Failed to create snapshot: {e}"))?;
                }
            }
            Ok(())
        }
        .await;

        if let Err(msg) = result {
            report_nonfatal("settings.snapshots", "Manual snapshot creation failed", &msg);
            create_error.set(Some(msg));
        } else {
            reload.with_mut(|r| *r = r.wrapping_add(1));
        }
        creating.set(false);
    };

    let snapshot_entries = entries().unwrap_or_default();
    let now = now_epoch_millis();

    rsx! {
        details { class: "collapse collapse-arrow bg-base-200 rounded-box shadow-md",
            summary { class: "collapse-title text-[0.75rem] font-medium", "Snapshot History" }
            div { class: "collapse-content space-y-4 text-[0.75rem]",
                p { class: "text-base-content/60",
                    "Auto-created when data compacts. Local to this device only."
                }

                // Retention policy
                div { class: "flex items-center gap-2",
                    span { class: "flex-1", "Retention" }
                    select {
                        class: "select select-sm w-32",
                        value: match retention() {
                            RetentionPolicy::Days30 => "30",
                            RetentionPolicy::Days90 => "90",
                            RetentionPolicy::Forever => "forever",
                        },
                        onchange: move |e: Event<FormData>| {
                            let policy = match e.value().as_str() {
                                "90" => RetentionPolicy::Days90,
                                "forever" => RetentionPolicy::Forever,
                                _ => RetentionPolicy::Days30,
                            };
                            if retention_rank(policy) < retention_rank(retention()) {
                                pending_policy.set(Some(policy));
                            } else {
                                apply_retention_policy(policy, &mut retention, reload);
                            }
                        },
                        option { value: "30", "30 days" }
                        option { value: "90", "90 days" }
                        option { value: "forever", "Forever" }
                    }
                }

                // Tabs
                div { class: "tabs tabs-box justify-center",
                    for (label, variant) in [
                        ("TOTP", SnapshotTab::Totp),
                        ("Contacts", SnapshotTab::Contacts),
                        ("Chats", SnapshotTab::Conversations),
                    ] {
                        button {
                            class: if active_tab() == variant { "tab tab-active" } else { "tab" },
                            onclick: move |_| active_tab.set(variant),
                            {label}
                        }
                    }
                }

                // Snapshot list
                if snapshot_entries.is_empty() {
                    div { class: "text-center text-base-content/50 py-4", "No snapshots yet" }
                } else {
                    ul { class: "list bg-base-100 rounded-box",
                        for entry in snapshot_entries.iter().rev() {
                            li { class: "list-row",
                                div { class: "flex-1",
                                    div { "{format_local_ymdhm_from_millis(entry.timestamp)}" }
                                    div { class: "text-base-content/60",
                                        "{format_bytes(entry.size)} · {format_age(now, entry.timestamp)}"
                                    }
                                }
                            }
                        }
                    }
                }

                // Manual snapshot
                if let Some(msg) = create_error() {
                    div { class: "text-error text-xs text-center", "{msg}" }
                }
                button {
                    class: "btn btn-sm btn-outline btn-block",
                    disabled: creating(),
                    onclick: create_snapshot,
                    "Create Snapshot"
                }
            }
        }
    }
}

/// Retention downgrade confirmation modal.
#[component]
fn RetentionConfirmModal(
    retention_dialog_id: String,
    mut pending_policy: Signal<Option<RetentionPolicy>>,
    mut retention: Signal<RetentionPolicy>,
    reload: Signal<u32>,
) -> Element {
    if pending_policy().is_none() {
        return rsx! {};
    }

    rsx! {
        ModalDialog {
            dialog_id: retention_dialog_id.clone(),
            title: "Reduce backup retention?",
            title_class: "text-warning",
            on_close: move |()| pending_policy.set(None),

            p { class: "py-1",
                "Snapshots older than the new limit will be permanently deleted from this device."
            }
            div { class: "modal-action flex gap-2",
                button {
                    class: "btn btn-sm",
                    autofocus: true,
                    onclick: {
                        let dialog_id = retention_dialog_id.clone();
                        move |_| {
                            close_modal_dialog(&dialog_id);
                            pending_policy.set(None);
                        }
                    },
                    "Cancel"
                }
                button {
                    class: "btn btn-sm btn-warning",
                    onclick: move |_| {
                        close_modal_dialog(&retention_dialog_id);
                        if let Some(policy) = pending_policy.take() {
                            apply_retention_policy(policy, &mut retention, reload);
                        }
                    },
                    "Delete old backups"
                }
            }
        }
    }
}

/// Import password entry modal.
#[component]
fn ImportPasswordModal(
    import_dialog_id: String,
    mut import_file_bytes: Signal<Option<Vec<u8>>>,
    mut import_password: Signal<String>,
    mut import_error: Signal<Option<String>>,
    mut importing: Signal<bool>,
    mut import_sections: Signal<Option<BackupSections>>,
) -> Element {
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
                let msg = if e.to_string().contains("decrypt") || e.to_string().contains("AEAD") {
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
fn ImportMergeModal(
    import_merge_dialog_id: String,
    mut import_file_bytes: Signal<Option<Vec<u8>>>,
    mut import_error: Signal<Option<String>>,
    mut import_sections: Signal<Option<BackupSections>>,
    mut import_success: Signal<bool>,
    mut reload: Signal<u32>,
    mut import_password: Signal<String>,
) -> Element {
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
                    p { strong { "Replace" } " — Overwrites current data entirely with the backup." }
                    p { strong { "Merge" } " — Adds backup items that don\u{2019}t already exist." }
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
