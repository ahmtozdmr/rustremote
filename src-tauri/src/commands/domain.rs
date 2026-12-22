//! Domain logins of the default credentials (used for RDP).

use rustremote_core::DomainCredential;
use rustremote_crypto::SecretString;
use serde::Deserialize;
use tauri::State;
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::state::{with_vault, AppState};

/// Entry form.
#[derive(Deserialize)]
pub struct DomainInput {
    /// Entry to change; `None` adds one.
    id: Option<Uuid>,
    /// Names of the domain.
    names: Vec<String>,
    /// User name.
    username: String,
    /// New password; `None` keeps the stored one.
    password: Option<String>,
}

/// All domain logins, without passwords.
#[tauri::command]
pub async fn domain_credentials_list(
    state: State<'_, AppState>,
) -> AppResult<Vec<DomainCredential>> {
    with_vault(state.vault_slot(), |vault| Ok(vault.domain_credentials()?)).await
}

/// Add or change a domain login; returns the refreshed list. The password goes
/// straight into the vault and is never logged.
#[tauri::command]
pub async fn domain_credential_save(
    input: DomainInput,
    state: State<'_, AppState>,
) -> AppResult<Vec<DomainCredential>> {
    let password = input
        .password
        .filter(|p| !p.is_empty())
        .map(SecretString::new);
    if input.id.is_none() && password.is_none() {
        return Err(AppError::PasswordRequired);
    }
    with_vault(state.vault_slot(), move |vault| {
        let existing = vault.domain_credentials()?;
        let id = input.id.unwrap_or_else(Uuid::new_v4);
        let entry = DomainCredential::checked(id, &input.names, &input.username, &existing)?;
        vault.save_domain_credential(entry, password.as_ref())?;
        Ok(vault.domain_credentials()?)
    })
    .await
}

/// Delete a domain login and its password; returns the refreshed list.
#[tauri::command]
pub async fn domain_credential_delete(
    id: Uuid,
    state: State<'_, AppState>,
) -> AppResult<Vec<DomainCredential>> {
    with_vault(state.vault_slot(), move |vault| {
        vault.delete_domain_credential(id)?;
        Ok(vault.domain_credentials()?)
    })
    .await
}
