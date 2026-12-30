//! Application preferences and master-password change.

use rustremote_core::app_settings::SecuritySettings;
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
    /// Language chosen in the installer, to start with before one is stored.
    pub setup_language: Option<&'static str>,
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
        setup_language: crate::setup_language::chosen(),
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

/// What a restore did with the app settings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingsRestored {
    /// Nobody asked for them.
    #[default]
    NotAsked,
    /// The backup has none: it is from 0.3.0 or older, or of one folder.
    NotInBackup,
    /// They count from now on.
    Restored,
    /// The same, but automatic backups wait for a backup password.
    BackupsOff,
}

/// Folders named in `settings`.
pub(crate) fn settings_folders(settings: &AppSettings) -> impl Iterator<Item = &String> {
    [
        &settings.logging.dir,
        &settings.backup.dir,
        &settings.sftp.default_local_dir,
    ]
    .into_iter()
    .flatten()
}

/// What the settings of a backup would make less safe than it is here: keys of
/// [`SecuritySettings`].
pub(crate) fn less_safe(here: &SecuritySettings, saved: &SecuritySettings) -> Vec<&'static str> {
    // 0 minutes = never.
    let minutes = |settings: &SecuritySettings| settings.auto_lock_minutes.wrapping_sub(1);
    let checks = [
        (
            "ask_new_host_keys",
            here.ask_new_host_keys && !saved.ask_new_host_keys,
        ),
        (
            "check_rdp_certificates",
            here.check_rdp_certificates && !saved.check_rdp_certificates,
        ),
        (
            "modern_ssh_only",
            here.modern_ssh_only && !saved.modern_ssh_only,
        ),
        ("auto_lock_minutes", minutes(saved) > minutes(here)),
        (
            "lock_closes_sessions",
            here.lock_closes_sessions && !saved.lock_closes_sessions,
        ),
        (
            "lock_with_windows",
            here.lock_with_windows && !saved.lock_with_windows,
        ),
    ];
    let lost = checks.into_iter().filter(|(_, less)| *less);
    lost.map(|(key, _)| key).collect()
}

/// Take over the app settings of a backup. A folder that is not on this
/// computer (one of `missing`) is not taken over, and what is safer here stays
/// unless `lower_security`.
pub(crate) fn restore_settings(
    vault: &Vault,
    saved: Option<&AppSettings>,
    missing: &[String],
    lower_security: bool,
) -> AppResult<SettingsRestored> {
    let Some(mut next) = saved.cloned() else {
        return Ok(SettingsRestored::NotInBackup);
    };
    let here = vault.load_app_settings()?;
    if !lower_security {
        for key in less_safe(&here.security, &next.security) {
            match key {
                "ask_new_host_keys" => next.security.ask_new_host_keys = true,
                "check_rdp_certificates" => next.security.check_rdp_certificates = true,
                "modern_ssh_only" => next.security.modern_ssh_only = true,
                "lock_closes_sessions" => next.security.lock_closes_sessions = true,
                "lock_with_windows" => next.security.lock_with_windows = true,
                _ => next.security.auto_lock_minutes = here.security.auto_lock_minutes,
            }
        }
    }
    let keep = |dir: &mut Option<String>, own: Option<String>| {
        if dir.as_ref().is_some_and(|dir| missing.contains(dir)) {
            *dir = own;
        }
    };
    keep(&mut next.logging.dir, here.logging.dir);
    keep(&mut next.backup.dir, here.backup.dir);
    keep(
        &mut next.sftp.default_local_dir,
        here.sftp.default_local_dir,
    );
    next.general.look = next.general.look.or(here.general.look);
    next.general.advanced = next.general.advanced.or(here.general.advanced);
    next.general.language = next.general.language.or(here.general.language);
    // The backup password is not in the backup, and a restore never ends the
    // backups of this computer.
    let wanted = next.backup.enabled || here.backup.enabled;
    next.backup.enabled = wanted && crate::auto_backup::has_password(vault)?;
    let done = match wanted && !next.backup.enabled {
        true => SettingsRestored::BackupsOff,
        false => SettingsRestored::Restored,
    };
    vault.save_app_settings(next)?;
    Ok(done)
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

    #[test]
    fn settings_of_a_backup_leave_what_belongs_to_this_computer() {
        let vault = Vault::open_in_memory().unwrap();
        let mut here = AppSettings::default();
        here.general.look = Some("neon".into());
        here.general.advanced = Some(false);
        here.general.language = Some("en".into());
        here.logging.dir = Some("/here/logs".into());
        vault.save_app_settings(here.clone()).unwrap();
        assert_eq!(
            restore_settings(&vault, None, &[], false).unwrap(),
            SettingsRestored::NotInBackup
        );
        assert_eq!(vault.load_app_settings().unwrap(), here);

        let mut saved = AppSettings::default();
        saved.general.theme = "nord".into();
        saved.terminal.font_size = 17;
        saved.logging.dir = Some("D:\\logs".into());
        saved.sftp.default_local_dir = Some("/both".into());
        let folders: Vec<_> = settings_folders(&saved).cloned().collect();
        assert_eq!(folders, ["D:\\logs", "/both"]);
        let done = restore_settings(&vault, Some(&saved), &["D:\\logs".into()], false).unwrap();
        assert_eq!(done, SettingsRestored::Restored);
        let now = vault.load_app_settings().unwrap();
        assert_eq!(
            (now.general.theme.as_str(), now.terminal.font_size),
            ("nord", 17)
        );
        assert_eq!(now.logging.dir.as_deref(), Some("/here/logs"));
        assert_eq!(now.sftp.default_local_dir.as_deref(), Some("/both"));
        // Not chosen yet when the backup was written.
        assert_eq!(now.general.look.as_deref(), Some("neon"));
        assert_eq!(now.general.advanced, Some(false));
        assert_eq!(now.general.language.as_deref(), Some("en"));
    }

    #[test]
    fn a_backup_makes_nothing_less_safe_unasked() {
        let vault = Vault::open_in_memory().unwrap();
        let mut here = AppSettings::default();
        here.security.auto_lock_minutes = 10;
        here.security.lock_closes_sessions = true;
        here.security.modern_ssh_only = true;
        vault.save_app_settings(here.clone()).unwrap();
        let mut saved = AppSettings::default();
        saved.security.check_rdp_certificates = false;
        saved.security.auto_lock_minutes = 0;
        assert_eq!(
            less_safe(&here.security, &saved.security),
            [
                "check_rdp_certificates",
                "modern_ssh_only",
                "auto_lock_minutes",
                "lock_closes_sessions"
            ]
        );
        // Sooner is safer, and what is off here cannot get worse.
        assert!(less_safe(&saved.security, &here.security).is_empty());

        restore_settings(&vault, Some(&saved), &[], false).unwrap();
        assert_eq!(vault.load_app_settings().unwrap().security, here.security);
        restore_settings(&vault, Some(&saved), &[], true).unwrap();
        assert_eq!(vault.load_app_settings().unwrap().security, saved.security);
    }

    #[test]
    fn automatic_backups_are_not_switched_on_without_a_password_nor_off() {
        let mut vault = Vault::open_in_memory().unwrap();
        vault.initialize(&SecretString::new("master")).unwrap();
        let mut saved = AppSettings::default();
        saved.backup.enabled = true;
        saved.backup.keep = 30;
        let enabled = |vault: &Vault| vault.load_app_settings().unwrap().backup.enabled;
        let done = restore_settings(&vault, Some(&saved), &[], false).unwrap();
        assert_eq!(
            (done, enabled(&vault)),
            (SettingsRestored::BackupsOff, false)
        );
        assert_eq!(vault.load_app_settings().unwrap().backup.keep, 30);

        crate::auto_backup::set_password(&vault, &SecretString::new("backup-pw")).unwrap();
        let done = restore_settings(&vault, Some(&saved), &[], false).unwrap();
        assert_eq!((done, enabled(&vault)), (SettingsRestored::Restored, true));
        // A backup taken before they were switched on.
        saved.backup.enabled = false;
        restore_settings(&vault, Some(&saved), &[], false).unwrap();
        assert!(enabled(&vault));
    }
}
