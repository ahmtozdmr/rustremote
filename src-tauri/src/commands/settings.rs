//! Application preferences and master-password change.

use rustremote_core::workspace::LayoutTab;
use rustremote_core::{AppSettings, Layout, NodeId};
use rustremote_crypto::SecretString;
use rustremote_storage::Vault;
use tauri::State;

use crate::error::{AppError, AppResult};
use crate::state::{with_vault, AppState};

/// Hosts of the tabs that were open; all that versions before 0.2.8 know.
const LAST_SESSION_KEY: &str = "last_session";
/// The same tabs with their split screens.
const LAST_LAYOUT_KEY: &str = "last_layout";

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

/// Hosts of a layout as stored under [`LAST_SESSION_KEY`].
fn session_hosts(layout: &Layout) -> Vec<NodeId> {
    let hosts = layout.tabs.iter().filter(|tab| !tab.management);
    hosts.map(|tab| tab.node).collect()
}

/// The stored layout, or plain tabs when an older version ran last.
fn last_layout(vault: &Vault) -> AppResult<Layout> {
    let hosts: Vec<NodeId> = match vault.get_value(LAST_SESSION_KEY)? {
        Some(json) => serde_json::from_str(&json).unwrap_or_default(),
        None => Vec::new(),
    };
    let layout: Option<Layout> = vault
        .get_value(LAST_LAYOUT_KEY)?
        .and_then(|json| serde_json::from_str(&json).ok());
    Ok(match layout {
        Some(layout) if session_hosts(&layout) == hosts => layout,
        _ => Layout {
            tabs: hosts
                .into_iter()
                .map(|node| LayoutTab {
                    node,
                    management: false,
                    sftp: false,
                })
                .collect(),
            ..Layout::default()
        },
    }
    .cleaned())
}

fn store_last_layout(vault: &Vault, layout: Layout) -> AppResult<()> {
    let json = |err: serde_json::Error| AppError::Invalid(err.to_string());
    let layout = layout.cleaned();
    let hosts = serde_json::to_string(&session_hosts(&layout)).map_err(json)?;
    let layout = serde_json::to_string(&layout).map_err(json)?;
    vault.set_value(LAST_SESSION_KEY, &hosts)?;
    vault.set_value(LAST_LAYOUT_KEY, &layout)?;
    Ok(())
}

/// Tabs and split screens that were open when the app was last used.
#[tauri::command]
pub async fn last_session_get(state: State<'_, AppState>) -> AppResult<Layout> {
    with_vault(state.vault_slot(), |vault| last_layout(vault)).await
}

/// Remember the open tabs and their split screens.
#[tauri::command]
pub async fn last_session_set(layout: Layout, state: State<'_, AppState>) -> AppResult<()> {
    with_vault(state.vault_slot(), move |vault| {
        store_last_layout(vault, layout)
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
    let done = with_vault(state.vault_slot(), move |vault| {
        if !vault.is_unlocked() {
            return Err(AppError::VaultClosed);
        }
        vault.change_password(&old, &new)?;
        Ok(())
    })
    .await;
    crate::hello::tidy(&state).await;
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustremote_core::workspace::{LayoutSplit, SplitDirection};

    #[test]
    fn the_last_layout_yields_to_the_tabs_of_an_older_version() {
        let vault = Vault::open_in_memory().unwrap();
        assert_eq!(last_layout(&vault).unwrap(), Layout::default());
        let tab = |management| LayoutTab {
            node: NodeId::new(),
            management,
            sftp: !management,
        };
        let layout = Layout {
            tabs: vec![tab(false), tab(true), tab(false)],
            splits: vec![LayoutSplit {
                first: 2,
                second: 0,
                direction: SplitDirection::Row,
                ratio: 0.4,
            }],
            active: Some(1),
        };
        store_last_layout(&vault, layout.clone()).unwrap();
        assert_eq!(last_layout(&vault).unwrap(), layout);

        // 0.2.6 and older write only the list of hosts.
        let other = NodeId::new();
        let hosts = serde_json::to_string(&[other]).unwrap();
        vault.set_value(LAST_SESSION_KEY, &hosts).unwrap();
        let plain = last_layout(&vault).unwrap();
        assert_eq!((plain.tabs.len(), plain.tabs[0].node), (1, other));
        assert!(plain.splits.is_empty());
    }
}
