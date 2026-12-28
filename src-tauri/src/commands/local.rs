//! Files on this computer, for the local side of the SFTP panel and folder transfers.
//!
//! Only listing and creating folders: nothing here deletes or changes a file.

use std::fs::{self, Metadata};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use rustremote_proto_ssh::sftp::{sort_entries, CancelFlag};
use rustremote_proto_ssh::{ProtoSshError, RemoteEntry, RemoteStat};
use serde::Serialize;
use tauri::Manager;

use crate::error::{AppError, AppResult};

/// Content of a local folder.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalFolder {
    /// Absolute path of the folder.
    path: String,
    /// The folder above; none for a drive or `/`.
    parent: Option<String>,
    entries: Vec<RemoteEntry>,
}

impl LocalFolder {
    /// The shares of a server, as folders of `\\\\host`.
    pub(super) fn of_shares(host: &str, shares: Vec<String>) -> Self {
        let entries = shares.into_iter().map(|name| RemoteEntry {
            path: format!(r"{host}\{name}"),
            name,
            is_dir: true,
            is_symlink: false,
            size: 0,
            modified_unix: None,
            permissions: None,
        });
        Self {
            path: host.to_owned(),
            parent: None,
            entries: entries.collect(),
        }
    }
}

fn io(err: std::io::Error) -> AppError {
    AppError::Io(err.to_string())
}

/// File work may wait for a disk or a network drive.
pub(super) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> AppResult<T> + Send + 'static,
) -> AppResult<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| AppError::Join)?
}

/// Read a file to its end, block by block.
pub(super) fn read_all(
    path: &Path,
    cancel: &CancelFlag,
    mut on_data: impl FnMut(&[u8]),
) -> AppResult<()> {
    let mut file = fs::File::open(path).map_err(io)?;
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        if cancel.is_cancelled() {
            return Err(AppError::Cancelled);
        }
        match file.read(&mut buf).map_err(io)? {
            0 => return Ok(()),
            n => on_data(&buf[..n]),
        }
    }
}

#[cfg(unix)]
fn mode(meta: &Metadata) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    Some(meta.permissions().mode())
}

#[cfg(not(unix))]
fn mode(_: &Metadata) -> Option<u32> {
    None
}

pub(super) fn list(path: &Path) -> AppResult<LocalFolder> {
    let path = std::path::absolute(path).map_err(io)?;
    let mut entries = Vec::new();
    for item in fs::read_dir(&path).map_err(io)? {
        let item = item.map_err(io)?;
        // Of the entry itself, not of a link's target. On Windows it comes with
        // the list, without asking a server again for every file.
        let Ok(meta) = item.metadata() else {
            continue;
        };
        entries.push(RemoteEntry {
            name: item.file_name().to_string_lossy().into_owned(),
            path: item.path().to_string_lossy().into_owned(),
            is_dir: meta.is_dir(),
            is_symlink: meta.file_type().is_symlink(),
            size: if meta.is_dir() { 0 } else { meta.len() },
            modified_unix: meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|age| age.as_secs()),
            permissions: mode(&meta),
        });
    }
    sort_entries(&mut entries);
    Ok(LocalFolder {
        parent: path.parent().map(|p| p.to_string_lossy().into_owned()),
        path: path.to_string_lossy().into_owned(),
        entries,
    })
}

/// Returns whether the folder was created now.
fn ensure_dir(path: &Path) -> AppResult<bool> {
    match fs::create_dir(path) {
        Ok(()) => Ok(true),
        Err(_) if path.is_dir() => Ok(false),
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            Err(ProtoSshError::AlreadyExists.into())
        }
        Err(err) => Err(io(err)),
    }
}

/// List a local folder (folders first).
#[tauri::command]
pub async fn local_list(path: String) -> AppResult<LocalFolder> {
    blocking(move || list(Path::new(&path))).await
}

/// What a local path is; links are followed.
#[tauri::command]
pub async fn local_stat(path: String) -> AppResult<RemoteStat> {
    blocking(move || {
        let meta = fs::metadata(path).map_err(io)?;
        Ok(RemoteStat {
            is_dir: meta.is_dir(),
            size: meta.len(),
        })
    })
    .await
}

/// Make sure a local folder exists. Returns whether it is new.
#[tauri::command]
pub async fn local_ensure_dir(path: String) -> AppResult<bool> {
    blocking(move || ensure_dir(Path::new(&path))).await
}

/// Where the local side starts: the downloads folder, else the home folder.
#[tauri::command]
pub fn local_start(app: tauri::AppHandle) -> AppResult<String> {
    let paths = app.path();
    let found = paths.download_dir().ok().filter(|dir| dir.is_dir());
    let dir: PathBuf = match found {
        Some(dir) => dir,
        None => paths
            .home_dir()
            .map_err(|err| AppError::Io(err.to_string()))?,
    };
    Ok(dir.to_string_lossy().into_owned())
}

/// The drives of this computer (`C:\`, ...); empty where there are none.
#[tauri::command]
pub fn local_drives() -> Vec<String> {
    drives()
}

#[cfg(windows)]
fn drives() -> Vec<String> {
    // SAFETY: takes no arguments and only returns a bit mask.
    let mask = unsafe { windows::Win32::Storage::FileSystem::GetLogicalDrives() };
    ('A'..='Z')
        .enumerate()
        .filter(|(bit, _)| mask & (1 << bit) != 0)
        .map(|(_, letter)| format!("{letter}:\\"))
        .collect()
}

#[cfg(not(windows))]
fn drives() -> Vec<String> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::{ensure_dir, list};

    #[test]
    fn lists_folders_first_and_creates_folders_once() {
        let dir = std::env::temp_dir().join(format!("rustremote-local-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(ensure_dir(&dir).unwrap());
        assert!(!ensure_dir(&dir).unwrap());
        std::fs::write(dir.join("a.txt"), "12345").unwrap();
        assert!(ensure_dir(&dir.join("z")).unwrap());
        // A file is never replaced by a folder.
        assert!(ensure_dir(&dir.join("a.txt")).is_err());
        assert!(ensure_dir(&dir.join("missing").join("x")).is_err());
        let seen = list(&dir).unwrap();
        let names: Vec<_> = seen
            .entries
            .iter()
            .map(|e| (e.name.as_str(), e.is_dir, e.size))
            .collect();
        assert_eq!(names, [("z", true, 0), ("a.txt", false, 5)]);
        assert!(seen.parent.is_some());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_shown_as_a_link() {
        let dir = std::env::temp_dir().join(format!("rustremote-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::os::unix::fs::symlink("/", dir.join("root")).unwrap();
        let seen = list(&dir).unwrap();
        assert!(seen.entries[0].is_symlink && !seen.entries[0].is_dir);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
