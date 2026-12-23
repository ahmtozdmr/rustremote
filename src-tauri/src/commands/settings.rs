//! Application preferences and master-password change.

use rustremote_core::AppSettings;
use rustremote_crypto::SecretString;
use tauri::State;

use crate::error::{AppError, AppResult};
use crate::state::{with_vault, AppState};

const LAST_SESSION_KEY: &str = "last_session";
const MAX_RESTORED_TABS: usize = 32;

/// How the app stores its data (shown in Settings > Genel).
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    /// Running in portable mode (data next to the executable).
    pub portable: bool,
    /// Installed from the Microsoft Store, which also updates it.
    pub store: bool,
    /// Folder holding the vault and the other app data.
    pub data_dir: String,
    /// App version.
    pub version: String,
    /// Whether RDP tabs can use the Windows RDP control (`mstscax.dll`).
    pub native_rdp: bool,
    /// Whether shares of a host can be opened in File Explorer.
    pub smb_shares: bool,
}

/// Portable / standard mode, data folder and version.
#[tauri::command]
pub fn app_info(app: tauri::AppHandle) -> AppResult<AppInfo> {
    use tauri::Manager as _;
    let data_dir = app
        .path()
        .app_data_dir()
        .map_err(|err| crate::error::AppError::Io(err.to_string()))?;
    Ok(AppInfo {
        portable: crate::portable::active_dir().is_some(),
        store: crate::store_package::active(),
        data_dir: data_dir.display().to_string(),
        version: app.package_info().version.to_string(),
        native_rdp: crate::commands::native_rdp::AVAILABLE,
        smb_shares: crate::commands::smb::AVAILABLE,
    })
}

/// Read application preferences (defaults when never saved). Works while locked.
#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> AppResult<AppSettings> {
    with_vault(state.vault_slot(), |vault| Ok(vault.load_app_settings()?)).await
}

/// Save application preferences; returns the normalized values that were stored.
#[tauri::command]
pub async fn update_settings(
    settings: AppSettings,
    state: State<'_, AppState>,
) -> AppResult<AppSettings> {
    with_vault(state.vault_slot(), move |vault| {
        Ok(vault.save_app_settings(settings)?)
    })
    .await
}

/// Node ids of the tabs that were open when the app was last used.
#[tauri::command]
pub async fn last_session_get(state: State<'_, AppState>) -> AppResult<Vec<String>> {
    with_vault(state.vault_slot(), |vault| {
        Ok(match vault.get_value(LAST_SESSION_KEY)? {
            Some(json) => serde_json::from_str(&json).unwrap_or_default(),
            None => Vec::new(),
        })
    })
    .await
}

/// Remember the node ids of the currently open tabs.
#[tauri::command]
pub async fn last_session_set(ids: Vec<String>, state: State<'_, AppState>) -> AppResult<()> {
    let ids: Vec<String> = ids.into_iter().take(MAX_RESTORED_TABS).collect();
    let json = serde_json::to_string(&ids).map_err(|err| AppError::Invalid(err.to_string()))?;
    with_vault(state.vault_slot(), move |vault| {
        vault.set_value(LAST_SESSION_KEY, &json)?;
        Ok(())
    })
    .await
}

/// Change the master password (re-encrypts all stored credentials).
#[tauri::command]
pub async fn vault_change_password(
    old_password: String,
    new_password: String,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let old = SecretString::new(old_password);
    let new = SecretString::new(new_password);
    if new.expose().chars().count() < 8 {
        return Err(AppError::Invalid(
            "master password must be at least 8 characters".into(),
        ));
    }
    with_vault(state.vault_slot(), move |vault| {
        if !vault.is_unlocked() {
            return Err(AppError::VaultClosed);
        }
        vault.change_password(&old, &new)?;
        Ok(())
    })
    .await
}
