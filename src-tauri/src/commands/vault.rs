//! Vault lifecycle commands: open, create master password, unlock, lock.

use rustremote_crypto::SecretString;
use rustremote_storage::hello::{HelloLevel, HelloState};
use rustremote_storage::seal::Change;
use rustremote_storage::Vault;
use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use crate::beta::{self, BetaNotice};
use crate::error::{AppError, AppResult};
use crate::state::{lock_vault, AppState};

/// Vault status reported to the UI.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultStatus {
    /// A master password has been set.
    pub initialized: bool,
    /// The vault is currently unlocked.
    pub unlocked: bool,
    /// A recovery key exists.
    pub recovery: bool,
    /// It was made by a version whose keys outlive a change of the password.
    pub recovery_old: bool,
    /// The vault opens without a master password.
    pub passwordless: bool,
    /// Host names and addresses are encrypted in the file, see
    /// [`vault_encrypt_hosts`].
    pub hosts_encrypted: bool,
    /// Whether Windows Hello can open the vault now.
    pub hello: HelloState,
    /// When Windows Hello may open it; `None` when it is off.
    pub hello_level: Option<HelloLevel>,
    /// The password was right, but the vault waits for [`vault_accept_changes`].
    pub changes: Option<VaultChanges>,
}

/// What was changed in the file without the password.
#[derive(Debug, Clone, Serialize)]
pub struct VaultChanges {
    /// How many there are.
    total: usize,
    /// The first [`MAX_CHANGES`] of them.
    list: Vec<Change>,
}

/// More than anybody reads.
const MAX_CHANGES: usize = 200;

fn changes_of(vault: &Vault) -> Option<VaultChanges> {
    let all = vault.changes();
    (!all.is_empty()).then(|| VaultChanges {
        total: all.len(),
        list: all.iter().take(MAX_CHANGES).cloned().collect(),
    })
}

pub(super) fn status_of(vault: &Vault) -> AppResult<VaultStatus> {
    let (hello, hello_level) = crate::hello::state(vault);
    Ok(VaultStatus {
        hello,
        hello_level,
        initialized: vault.is_initialized()?,
        unlocked: vault.is_unlocked(),
        recovery: vault.has_recovery_key()?,
        recovery_old: vault.recovery_key_is_old()?,
        passwordless: vault.is_passwordless()?,
        hosts_encrypted: vault.hosts_encrypted()?,
        changes: changes_of(vault),
    })
}

/// Open the vault database (creating it if needed) and report its status.
#[tauri::command]
pub async fn vault_status(app: AppHandle, state: State<'_, AppState>) -> AppResult<VaultStatus> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|err| AppError::Io(err.to_string()))?;
    let version = app.package_info().version.to_string();
    let slot = state.vault_slot();
    tokio::task::spawn_blocking(move || {
        let mut guard = lock_vault(&slot);
        if guard.is_none() {
            std::fs::create_dir_all(&dir).map_err(|err| AppError::Io(err.to_string()))?;
            let database = dir.join("rustremote.db");
            let notice = beta::before_open(&dir, &database, &version);
            let mut vault = Vault::open(&database)?;
            // A vault that cannot be written to can still be read.
            if let Err(err) = beta::after_open(&vault, &version, notice.as_ref()) {
                tracing::warn!("version not noted in the vault: {err}");
            }
            // Passwordless mode: open straight away at application start.
            vault.unlock_passwordless()?;
            *guard = Some(vault);
        }
        let vault = guard.as_ref().ok_or(AppError::VaultClosed)?;
        status_of(vault)
    })
    .await?
}

/// What the first start of a beta has to tell, until it was seen.
#[tauri::command]
pub async fn beta_notice(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<Option<BetaNotice>> {
    let version = app.package_info().version.to_string();
    crate::state::with_vault(state.vault_slot(), move |vault| {
        beta::notice(vault, &version)
    })
    .await
}

/// The person has read [`beta_notice`].
#[tauri::command]
pub async fn beta_notice_seen(state: State<'_, AppState>) -> AppResult<()> {
    crate::state::with_vault(state.vault_slot(), |vault| beta::notice_seen(vault)).await
}

/// Initialize a new vault with a master password (also unlocks it).
#[tauri::command]
pub async fn vault_create(password: String, state: State<'_, AppState>) -> AppResult<VaultStatus> {
    let secret = SecretString::new(password);
    if secret.expose().chars().count() < 8 {
        return Err(AppError::Invalid(
            "master password must be at least 8 characters".into(),
        ));
    }
    crate::state::with_vault(state.vault_slot(), move |vault| {
        vault.initialize(&secret)?;
        status_of(vault)
    })
    .await
}

/// First run without a master password: the vault opens automatically.
#[tauri::command]
pub async fn vault_create_passwordless(state: State<'_, AppState>) -> AppResult<VaultStatus> {
    crate::state::with_vault(state.vault_slot(), move |vault| {
        vault.initialize_passwordless()?;
        status_of(vault)
    })
    .await
}

/// Unlock an existing vault with the master password.
#[tauri::command]
pub async fn vault_unlock(password: String, state: State<'_, AppState>) -> AppResult<VaultStatus> {
    let secret = SecretString::new(password);
    crate::state::with_vault(state.vault_slot(), move |vault| {
        vault.unlock(&secret)?;
        status_of(vault)
    })
    .await
}

/// Open the vault although its file was changed outside the app: the person has
/// seen the changes.
#[tauri::command]
pub async fn vault_accept_changes(state: State<'_, AppState>) -> AppResult<VaultStatus> {
    crate::state::with_vault(state.vault_slot(), |vault| {
        vault.accept_changes()?;
        status_of(vault)
    })
    .await
}

/// Encrypt names and addresses of hosts in a vault made by a version up to 0.3.5.
/// Older versions cannot open it afterwards: the person has agreed to that.
#[tauri::command]
pub async fn vault_encrypt_hosts(state: State<'_, AppState>) -> AppResult<VaultStatus> {
    crate::state::with_vault(state.vault_slot(), |vault| {
        vault.encrypt_hosts()?;
        status_of(vault)
    })
    .await
}

/// Unlock a passwordless vault (after a manual or idle lock).
#[tauri::command]
pub async fn vault_unlock_passwordless(state: State<'_, AppState>) -> AppResult<VaultStatus> {
    crate::state::with_vault(state.vault_slot(), |vault| {
        if !vault.unlock_passwordless()? {
            return Err(AppError::Invalid("a master password is required".into()));
        }
        status_of(vault)
    })
    .await
}

/// Switch to passwordless mode after confirming the current master password.
#[tauri::command]
pub async fn vault_remove_password(
    password: String,
    state: State<'_, AppState>,
) -> AppResult<VaultStatus> {
    let current = SecretString::new(password);
    let done = crate::state::with_vault(state.vault_slot(), move |vault| {
        if !vault.is_unlocked() {
            return Err(AppError::VaultClosed);
        }
        vault.remove_password(&current)?;
        status_of(vault)
    })
    .await;
    crate::hello::tidy(&state).await;
    done
}

/// Leave passwordless mode by setting a new master password.
#[tauri::command]
pub async fn vault_set_password(
    password: String,
    state: State<'_, AppState>,
) -> AppResult<VaultStatus> {
    let new = SecretString::new(password);
    if new.expose().chars().count() < 8 {
        return Err(AppError::Invalid(
            "master password must be at least 8 characters".into(),
        ));
    }
    crate::state::with_vault(state.vault_slot(), move |vault| {
        if !vault.is_unlocked() {
            return Err(AppError::VaultClosed);
        }
        vault.set_password_from_passwordless(&new)?;
        status_of(vault)
    })
    .await
}

/// Lock the vault: its key leaves the memory. With `keep_sessions` what is
/// connected goes on behind the lock screen, else every session is closed.
/// Either way nothing new can be connected until the vault is open again.
#[tauri::command]
pub async fn vault_lock(
    keep_sessions: bool,
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<VaultStatus> {
    // First: nothing of a session stays on another monitor. The windows of tabs
    // are covered by their own pages.
    if keep_sessions {
        crate::web_popup::set_covered(&app, true);
    } else {
        super::tab_window::close_all(&app);
    }
    // These need a password for every host.
    state.stop_bulk_run();
    state.stop_daily_run();
    state.stop_firewall_run();
    state.capture().take();
    if keep_sessions {
        state.close_docker_hosts().await;
        state.close_linux_servers().await;
        state.forget_windows_servers();
    } else {
        state.close_all().await;
    }
    state.set_bulk_undo(None);
    state.set_inventory(None);
    if !keep_sessions {
        crate::commands::native_rdp::close_all(&app, &state).await;
    }
    let locked = crate::state::with_vault(state.vault_slot(), |vault| {
        vault.lock();
        status_of(vault)
    })
    .await;
    if locked.is_err() {
        crate::web_popup::set_covered(&app, false);
    }
    if !keep_sessions {
        // What came up between the two: from here on nothing new is let in.
        state.close_all().await;
        crate::commands::native_rdp::close_all(&app, &state).await;
    }
    // `mstsc.exe` stays open, but Windows need not keep its login.
    let _ = tokio::task::spawn_blocking(|| {
        crate::secret_clipboard::clear_now();
        rustremote_proto_rdp::forget_logins();
    })
    .await;
    locked
}

/// The lock screen is gone: windows that pages have opened can be seen again.
#[tauri::command]
pub async fn vault_uncover(app: AppHandle, state: State<'_, AppState>) -> AppResult<()> {
    if crate::state::with_vault(state.vault_slot(), |vault| Ok(vault.is_unlocked())).await? {
        crate::web_popup::set_covered(&app, false);
    }
    Ok(())
}

/// Generate or replace the recovery key (vault must be unlocked). The code
/// is returned once and never stored. It sets a new master password, so it
/// wants the old one: Windows Hello alone must not be enough for that.
#[tauri::command]
pub async fn vault_recovery_create(
    password: String,
    state: State<'_, AppState>,
) -> AppResult<String> {
    let password = SecretString::new(password);
    crate::state::with_vault(state.vault_slot(), move |vault| {
        if vault.is_passwordless()? {
            return Err(rustremote_storage::StorageError::MasterPasswordRequired.into());
        }
        vault.check_password(&password)?;
        Ok(vault.create_recovery_key()?.expose().to_owned())
    })
    .await
}

/// Forgotten master password: unlock with the recovery key and set a new password.
#[tauri::command]
pub async fn vault_recover(
    code: String,
    new_password: String,
    state: State<'_, AppState>,
) -> AppResult<VaultStatus> {
    let code = SecretString::new(code);
    let new = SecretString::new(new_password);
    if new.expose().chars().count() < 8 {
        return Err(AppError::Invalid(
            "master password must be at least 8 characters".into(),
        ));
    }
    let done = crate::state::with_vault(state.vault_slot(), move |vault| {
        vault.recover_with_key(&code, &new)?;
        status_of(vault)
    })
    .await;
    crate::hello::tidy(&state).await;
    done
}

/// Result of a vault reset.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResetOutcome {
    /// Where the old database was copied.
    pub backup: String,
    /// New (uninitialized) status.
    pub status: VaultStatus,
}

/// Back up the database next to it and start a fresh, empty vault.
/// `confirm` must be the literal word `SIFIRLA`.
#[tauri::command]
pub async fn vault_reset(
    confirm: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<ResetOutcome> {
    if confirm.trim() != "SIFIRLA" {
        return Err(AppError::Invalid("confirmation text does not match".into()));
    }
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|err| AppError::Io(err.to_string()))?;
    // They can be open behind the lock screen.
    super::tab_window::close_all(&app);
    crate::web_popup::close_all(&app);
    crate::web_popup::set_covered(&app, false);
    state.close_all().await;
    crate::commands::native_rdp::close_all(&app, &state).await;
    let done = crate::state::with_vault(state.vault_slot(), move |vault| {
        let mut backup = dir.join("rustremote.db.bak");
        if backup.exists() {
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            backup = dir.join(format!("rustremote-{stamp}.db.bak"));
        }
        vault.reset(&backup)?;
        Ok(ResetOutcome {
            backup: backup.display().to_string(),
            status: status_of(vault)?,
        })
    })
    .await;
    crate::hello::tidy(&state).await;
    done
}
