//! Smart folders: saved rules, evaluated by the UI.

use rustremote_core::SmartFolder;
use rustremote_storage::Vault;
use tauri::State;
use uuid::Uuid;

use crate::error::AppResult;
use crate::state::{with_vault, AppState};

/// All smart folders in alphabetical order.
#[tauri::command]
pub async fn smart_folder_list(state: State<'_, AppState>) -> AppResult<Vec<SmartFolder>> {
    with_vault(state.vault_slot(), |vault| Ok(vault.smart_folders()?)).await
}

/// Add a smart folder or replace the one with its id; returns the new list.
#[tauri::command]
pub async fn smart_folder_save(
    folder: SmartFolder,
    state: State<'_, AppState>,
) -> AppResult<Vec<SmartFolder>> {
    let folder = folder.checked()?;
    with_vault(state.vault_slot(), move |vault| {
        let mut list = vault.smart_folders()?;
        list.retain(|known| known.id != folder.id);
        list.push(folder);
        vault.set_smart_folders(list)?;
        Ok(vault.smart_folders()?)
    })
    .await
}

/// Delete a smart folder; its hosts stay. Returns the new list.
#[tauri::command]
pub async fn smart_folder_delete(
    id: Uuid,
    state: State<'_, AppState>,
) -> AppResult<Vec<SmartFolder>> {
    with_vault(state.vault_slot(), move |vault| {
        let mut list = vault.smart_folders()?;
        list.retain(|known| known.id != id);
        vault.set_smart_folders(list)?;
        Ok(vault.smart_folders()?)
    })
    .await
}

/// Add the smart folders of a backup. What exists here is kept.
pub fn restore(vault: &Vault, saved: &[SmartFolder]) -> AppResult<()> {
    let mut list = vault.smart_folders()?;
    for folder in saved {
        if list
            .iter()
            .any(|known| known.name == folder.name && known.query == folder.query)
        {
            continue;
        }
        let mut new = folder.clone();
        if list.iter().any(|known| known.id == new.id) {
            new.id = Uuid::new_v4();
        }
        list.push(new);
    }
    Ok(vault.set_smart_folders(list)?)
}
