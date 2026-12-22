//! Snippet / quick command library.

use rustremote_core::snippet::Snippet;
use tauri::State;
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::state::{with_vault, AppState};

/// All snippets in library order.
#[tauri::command]
pub async fn snippet_list(state: State<'_, AppState>) -> AppResult<Vec<Snippet>> {
    with_vault(state.vault_slot(), |vault| {
        Ok(vault.load_snippets()?.iter().cloned().collect())
    })
    .await
}

/// Insert or update a snippet; returns the refreshed list.
#[tauri::command]
pub async fn snippet_save(snippet: Snippet, state: State<'_, AppState>) -> AppResult<Vec<Snippet>> {
    if snippet.name.trim().is_empty() || snippet.command.is_empty() {
        return Err(AppError::Invalid("name and command are required".into()));
    }
    with_vault(state.vault_slot(), move |vault| {
        vault.upsert_snippet(&snippet)?;
        Ok(vault.load_snippets()?.iter().cloned().collect())
    })
    .await
}

/// Delete a snippet; returns the refreshed list.
#[tauri::command]
pub async fn snippet_delete(id: String, state: State<'_, AppState>) -> AppResult<Vec<Snippet>> {
    let id = Uuid::parse_str(&id).map_err(|_| AppError::Invalid("bad snippet id".into()))?;
    with_vault(state.vault_slot(), move |vault| {
        vault.delete_snippet(id)?;
        Ok(vault.load_snippets()?.iter().cloned().collect())
    })
    .await
}
