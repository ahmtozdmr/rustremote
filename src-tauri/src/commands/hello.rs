//! Commands for opening the vault with Windows Hello.

use rustremote_crypto::SecretString;
use rustremote_storage::hello::HelloLevel;
use rustremote_storage::StorageError;
use tauri::State;
use tokio::sync::{Mutex, MutexGuard};

use super::vault::{status_of, VaultStatus};
use crate::error::{AppError, AppResult};
use crate::hello::{self, HelloError, HelloSupport};
use crate::state::{with_vault, AppState};

/// Held while Windows asks: one window of Hello at a time.
static ASKING: Mutex<()> = Mutex::const_new(());

fn only_one() -> Result<MutexGuard<'static, ()>, HelloError> {
    ASKING.try_lock().map_err(|_| HelloError::Busy)
}

/// What this computer offers.
#[tauri::command]
pub async fn hello_support() -> AppResult<HelloSupport> {
    Ok(tokio::task::spawn_blocking(hello::support).await?)
}

/// The key would be as easy to copy as any file, so without a TPM it only
/// spares typing while the app runs.
async fn check_level(level: HelloLevel) -> AppResult<()> {
    if level == HelloLevel::Start && !hello_support().await?.tpm {
        return Err(HelloError::NoTpm.into());
    }
    Ok(())
}

/// Turn Windows Hello on. Asks for the master password again, and Windows asks
/// two or three times.
#[tauri::command]
pub async fn hello_enable(
    password: String,
    level: HelloLevel,
    state: State<'_, AppState>,
) -> AppResult<VaultStatus> {
    let _asking = only_one()?;
    check_level(level).await?;
    let password = SecretString::new(password);
    let typed = password.clone();
    // Before Windows asks anything.
    let old = with_vault(state.vault_slot(), move |vault| {
        if vault.is_passwordless()? {
            return Err(StorageError::HelloNeedsPassword.into());
        }
        vault.check_password(&typed)?;
        Ok(vault.hello_key_name())
    })
    .await?;
    let (request, key) = tokio::task::spawn_blocking(hello::set_up).await??;
    let name = request.key_name.clone();
    let done = with_vault(state.vault_slot(), move |vault| {
        vault.enable_hello(&password, level, request, &key)?;
        status_of(vault)
    })
    .await;
    // The key nobody needs: the one before, or the new one.
    let unused = if done.is_ok() { old } else { Some(name) };
    if let Some(name) = unused {
        let _ = tokio::task::spawn_blocking(move || hello::delete(&name)).await;
    }
    done
}

/// Change when Windows Hello may open the vault.
#[tauri::command]
pub async fn hello_level(
    password: String,
    level: HelloLevel,
    state: State<'_, AppState>,
) -> AppResult<VaultStatus> {
    check_level(level).await?;
    let password = SecretString::new(password);
    with_vault(state.vault_slot(), move |vault| {
        vault.set_hello_level(&password, level)?;
        status_of(vault)
    })
    .await
}

/// Turn Windows Hello off and delete its key.
#[tauri::command]
pub async fn hello_disable(state: State<'_, AppState>) -> AppResult<VaultStatus> {
    let _asking = only_one()?;
    let done = with_vault(state.vault_slot(), |vault| {
        if !vault.is_unlocked() {
            return Err(AppError::VaultClosed);
        }
        vault.disable_hello()?;
        status_of(vault)
    })
    .await;
    hello::tidy(&state).await;
    done
}

/// Open the vault with Windows Hello. The master password can be typed while
/// Windows asks: the vault is not held meanwhile.
#[tauri::command]
pub async fn hello_unlock(state: State<'_, AppState>) -> AppResult<VaultStatus> {
    let _asking = only_one()?;
    let request = with_vault(state.vault_slot(), |vault| Ok(vault.hello_request()))
        .await?
        .ok_or(StorageError::HelloNotReady)?;
    let answer = tokio::task::spawn_blocking(move || hello::ask(&request)).await?;
    with_vault(state.vault_slot(), move |vault| {
        match answer {
            Ok(key) => vault.unlock_with_hello(&key)?,
            Err(err) => {
                if err.counts() {
                    vault.hello_failed(err == HelloError::Lost)?;
                }
                return Err(err.into());
            }
        }
        status_of(vault)
    })
    .await
}
