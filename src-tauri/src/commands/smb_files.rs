//! Files in the shares of a host, for the copy between two servers. Windows only.
//!
//! Every share is connected in the session of this program, with the login that
//! was used for its host. The files pass through the memory of this computer and
//! are never written to its disk.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use rustremote_core::app_settings::SmbSettings;
use rustremote_core::smb::{share_of, Share, SmbError, SmbHost};
use rustremote_proto_ssh::TransferProgress;
use tauri::ipc::Channel;
use tauri::State;

use super::local::{blocking, list, LocalFolder};
use super::sftp::reporter;
use super::smb::{
    not_available, Asked, QuickLogin, SmbCredentials, SmbLogin, SmbOpened, AVAILABLE,
};
use crate::error::{AppError, AppResult};
use crate::state::{with_vault, AppState};

/// Hosts whose shares are in use, by `\\host` in lower case.
#[derive(Default)]
pub struct OpenHosts(HashMap<String, OpenHost>);

struct OpenHost {
    host: SmbHost,
    login: Arc<SmbLogin>,
    /// Connections made here, in lower case; `false` for one that was there before.
    paths: HashMap<String, bool>,
}

/// `\\host` of a path below it.
fn root_of(path: &str) -> Option<String> {
    let host = path.strip_prefix(r"\\")?.split('\\').next()?;
    (!host.is_empty()).then(|| format!(r"\\{}", host.to_lowercase()))
}

impl OpenHosts {
    /// Host and login for `path`, and whether its share is connected.
    fn find(&self, path: &str) -> Option<(SmbHost, Arc<SmbLogin>, bool)> {
        let open = self.0.get(&root_of(path)?)?;
        let known = share_of(path).is_some_and(|s| open.paths.contains_key(&s.to_lowercase()));
        Some((open.host.clone(), open.login.clone(), known))
    }

    /// Note a connection; `made`: it was not there before.
    fn add(&mut self, path: &str, made: bool) {
        if let Some(open) = root_of(path).and_then(|root| self.0.get_mut(&root)) {
            open.paths.entry(path.to_lowercase()).or_insert(made);
        }
    }

    /// Whether `path` is in a share that is connected.
    fn holds(&self, path: &str) -> bool {
        self.find(path).is_some_and(|(_, _, known)| known)
    }

    /// Forget everything. Returns the connections to close, `IPC$` last: it
    /// carries the login.
    fn take(&mut self) -> Vec<String> {
        let mut paths: Vec<_> = std::mem::take(&mut self.0)
            .into_values()
            .flat_map(|open| open.paths)
            .filter_map(|(path, made)| made.then_some(path))
            .collect();
        paths.sort_by_key(|path| (path.ends_with(r"\ipc$"), path.clone()));
        paths
    }
}

async fn settings(state: &AppState) -> AppResult<SmbSettings> {
    let settings = with_vault(state.vault_slot(), |vault| {
        Ok(vault.load_app_settings()?.smb)
    })
    .await?;
    if !settings.enabled {
        return Err(SmbError::Off.into());
    }
    Ok(settings)
}

/// Log in to a host for its shares, with its stored login or `one_time_creds`.
/// The path of the answer is `\\host`.
#[tauri::command]
pub async fn smb_files_open(
    node_id: Option<String>,
    host_override: Option<String>,
    one_time_creds: Option<SmbCredentials>,
    quick_connect: Option<QuickLogin>,
    state: State<'_, AppState>,
) -> AppResult<SmbOpened> {
    if !AVAILABLE {
        return Err(not_available());
    }
    let asked = Asked {
        node_id,
        host_override,
        one_time_creds,
        quick_connect,
    };
    let (host, login, settings) = asked.find(&state).await?;
    let login = match login {
        Ok(login) => Arc::new(login),
        Err(required) => return Ok(required),
    };
    let path = Share::Root.explorer_path(&host);
    let made = {
        let (host, login) = (host.clone(), login.clone());
        blocking(move || connect(&host, &Share::Root, &login, settings.require_encryption)).await?
    };
    let ipc = Share::Root.login_path(&host);
    let mut open = state.smb_hosts();
    let entry = open
        .0
        .entry(path.to_lowercase())
        .or_insert_with(|| OpenHost {
            host,
            login: login.clone(),
            paths: HashMap::new(),
        });
    entry.login = login;
    open.add(&ipc, made);
    Ok(SmbOpened::Opened {
        path,
        elevated: false,
    })
}

/// Content of `path`: the shares for `\\host`, else a folder in one of them.
#[tauri::command]
pub async fn smb_files_list(path: String, state: State<'_, AppState>) -> AppResult<LocalFolder> {
    let settings = settings(&state).await?;
    let (host, login, known) = state
        .smb_hosts()
        .find(&path)
        .ok_or_else(|| SmbError::NotOpen(path.clone()))?;
    let root = Share::Root.explorer_path(&host);
    if path.trim_end_matches('\\').eq_ignore_ascii_case(&root) {
        return blocking(move || Ok(LocalFolder::of_shares(&root, shares(&root)?))).await;
    }
    let share_path = share_of(&path)
        .ok_or_else(|| SmbError::NotOpen(path.clone()))?
        .to_owned();
    if !known {
        let share = Share::parse(&share_path[root.len() + 1..])?;
        let made =
            blocking(move || connect(&host, &share, &login, settings.require_encryption)).await?;
        state.smb_hosts().add(&share_path, made);
    }
    blocking(move || {
        // Asked every time: Windows may have connected again in the meantime.
        if settings.require_encryption && !encrypted(&share_path) {
            return Err(SmbError::NotEncrypted { target: share_path }.into());
        }
        list(Path::new(&path))
    })
    .await
}

/// Copy the file `source` as `name` into the folder `target_dir` of another
/// share, over a file of that name.
#[tauri::command]
pub async fn smb_files_copy(
    source: String,
    target_dir: String,
    name: String,
    transfer_id: String,
    on_progress: Channel<TransferProgress>,
    state: State<'_, AppState>,
) -> AppResult<u64> {
    let settings = settings(&state).await?;
    let target = target_path(&target_dir, &name)?;
    {
        let open = state.smb_hosts();
        for path in [&source, &target] {
            if !open.holds(path) {
                return Err(SmbError::NotOpen(path.clone()).into());
            }
        }
    }
    if source.to_lowercase() == target.to_lowercase() {
        return Err(SmbError::SameFile.into());
    }
    let transfer = state.start_transfer(transfer_id);
    let cancel = transfer.cancel.clone();
    let mut report = reporter(on_progress);
    blocking(move || {
        if settings.require_encryption {
            // As in the list: Windows may have connected again in the meantime.
            for path in [&source, &target] {
                let share = share_of(path).unwrap_or(path);
                if !encrypted(share) {
                    let target = share.to_owned();
                    return Err(SmbError::NotEncrypted { target }.into());
                }
            }
        }
        let copied =
            crate::file_copy::copy_file(Path::new(&source), Path::new(&target), |done, total| {
                report(TransferProgress {
                    transferred: done,
                    total: Some(total),
                });
                !cancel.is_cancelled()
            });
        copied
            .map_err(|err| AppError::Io(err.to_string()))?
            .ok_or(AppError::Cancelled)
    })
    .await
}

/// Close the connections made for the window, as far as no file is open on them.
#[tauri::command]
pub async fn smb_files_close(state: State<'_, AppState>) -> AppResult<()> {
    let paths = state.smb_hosts().take();
    blocking(move || {
        close(&paths);
        Ok(())
    })
    .await
}

/// A name must stay in its folder and must not name a stream (`a:b`).
fn target_path(dir: &str, name: &str) -> AppResult<String> {
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\', ':', '\0']) {
        return Err(AppError::Invalid("bad file name".into()));
    }
    Ok(format!(r"{}\{name}", dir.trim_end_matches('\\')))
}

/// Connect to a share; tells whether the connection is new.
#[cfg(windows)]
fn connect(host: &SmbHost, share: &Share, login: &SmbLogin, encrypt: bool) -> AppResult<bool> {
    let path = share.login_path(host);
    let before = crate::smb::connections();
    super::smb::log_in(host, share, login, encrypt)?;
    Ok(!before.iter().any(|c| c.path.eq_ignore_ascii_case(&path)))
}

/// Names of the shared folders. Where only administrators may ask for them,
/// the usual ones that can be opened.
#[cfg(windows)]
fn shares(root: &str) -> AppResult<Vec<String>> {
    match crate::smb::shares(root) {
        Ok(names) => Ok(names),
        Err(code) => {
            tracing::info!("smb: {root} does not list its shares, Windows error {code}");
            let there = |name: &String| Path::new(&format!(r"{root}\{name}")).is_dir();
            Ok(["C$", "D$", "E$"]
                .map(String::from)
                .into_iter()
                .filter(there)
                .collect())
        }
    }
}

#[cfg(windows)]
fn encrypted(share: &str) -> bool {
    crate::smb::is_encrypted(share)
}

#[cfg(windows)]
fn close(paths: &[String]) {
    for path in paths {
        crate::smb::cancel(path);
    }
}

#[cfg(not(windows))]
fn connect(_: &SmbHost, _: &Share, _: &SmbLogin, _: bool) -> AppResult<bool> {
    Err(not_available())
}

#[cfg(not(windows))]
fn shares(_: &str) -> AppResult<Vec<String>> {
    Err(not_available())
}

#[cfg(not(windows))]
fn encrypted(_: &str) -> bool {
    false
}

#[cfg(not(windows))]
fn close(_: &[String]) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(hosts: &mut OpenHosts, name: &str) {
        let host = SmbHost::parse(name).unwrap();
        hosts.0.insert(
            Share::Root.explorer_path(&host).to_lowercase(),
            OpenHost {
                host,
                login: Arc::new(SmbLogin::WindowsSession),
                paths: HashMap::new(),
            },
        );
    }

    #[test]
    fn only_paths_in_connected_shares_are_held() {
        let mut hosts = OpenHosts::default();
        open(&mut hosts, "SRV1");
        assert!(hosts.find(r"\\srv1").is_some());
        assert!(!hosts.holds(r"\\srv1\c$\a"));
        hosts.add(r"\\SRV1\C$", true);
        assert!(hosts.holds(r"\\srv1\c$") && hosts.holds(r"\\Srv1\c$\a\b.txt"));
        for path in [
            r"\\srv1",
            r"\\srv1\d$\a",
            r"\\srv1\c$x\a",
            r"\\srv1\c$\..\d$\a",
            r"\\srv10\c$\a",
            r"\\srv2\c$\a",
            r"C:\a",
            "/a",
        ] {
            assert!(!hosts.holds(path), "{path}");
        }
        assert!(hosts.find(r"\\srv2").is_none());
    }

    #[test]
    fn only_new_connections_are_closed_and_the_login_last() {
        let mut hosts = OpenHosts::default();
        open(&mut hosts, "a");
        open(&mut hosts, "b");
        for (path, made) in [
            (r"\\a\IPC$", true),
            (r"\\a\c$", true),
            (r"\\b\ipc$", false),
            (r"\\b\Logs", true),
            // Seen again: still made here.
            (r"\\a\C$", false),
        ] {
            hosts.add(path, made);
        }
        assert_eq!(hosts.take(), [r"\\a\c$", r"\\b\logs", r"\\a\ipc$"]);
        assert!(hosts.find(r"\\a").is_none());
    }

    #[test]
    fn a_name_stays_in_its_folder() {
        assert_eq!(target_path(r"\\s\c$\", "a.txt").unwrap(), r"\\s\c$\a.txt");
        assert_eq!(target_path(r"\\s\c$\x", "a").unwrap(), r"\\s\c$\x\a");
        for name in ["", ".", "..", r"..\a", "a/b", "a:b", "a\0"] {
            assert!(target_path(r"\\s\c$", name).is_err(), "{name:?}");
        }
    }
}
