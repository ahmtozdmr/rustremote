//! Settings > Backup: automatic backup status, password and "back up now".

use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use crate::auto_backup::{self, BackupState};
use crate::commands::import::backup_password;
use crate::error::{AppError, AppResult};
use crate::state::{with_vault, AppState};

/// Automatic backup status shown in the settings (no secrets).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoBackupStatus {
    /// A backup password is stored in the vault.
    pub has_password: bool,
    /// Folder used when none is configured.
    pub default_dir: String,
    /// Last runs.
    #[serde(flatten)]
    pub state: BackupState,
}

fn app_data(app: &AppHandle) -> AppResult<std::path::PathBuf> {
    app.path()
        .app_data_dir()
        .map_err(|err| AppError::Io(err.to_string()))
}

/// Last backup, last error and whether a password is set.
#[tauri::command]
pub async fn auto_backup_status(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<AutoBackupStatus> {
    let default_dir = auto_backup::backup_dir(None, &app_data(&app)?)
        .display()
        .to_string();
    with_vault(state.vault_slot(), move |vault| {
        Ok(AutoBackupStatus {
            has_password: auto_backup::has_password(vault)?,
            default_dir,
            state: auto_backup::load_state(vault)?,
        })
    })
    .await
}

/// Set the backup password (stored encrypted in the vault).
#[tauri::command]
pub async fn auto_backup_set_password(
    password: String,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let secret = backup_password(password)?;
    with_vault(state.vault_slot(), move |vault| {
        if !vault.is_unlocked() {
            return Err(AppError::VaultClosed);
        }
        auto_backup::set_password(vault, &secret)
    })
    .await
}

/// Write a backup now into `dir` (empty: the default folder). Older backups
/// are only cleaned up by the automatic runs.
#[tauri::command]
pub async fn auto_backup_now(
    dir: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<BackupState> {
    let dir = auto_backup::backup_dir(dir.as_deref(), &app_data(&app)?);
    auto_backup::run(state.vault_slot(), state.backup_guard(), dir, None).await
}
