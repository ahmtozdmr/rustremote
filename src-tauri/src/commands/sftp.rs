//! SFTP file manager commands, multiplexed over a tab's existing SSH session.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustremote_proto_ssh::sftp::join_remote_path;
use rustremote_proto_ssh::{
    LineEnding, RemoteEntry, RemoteStat, RemoteText, SavedText, SftpClient, TransferProgress,
};
use tauri::ipc::Channel;
use tauri::State;
use zeroize::Zeroizing;

use crate::error::{AppError, AppResult};
use crate::state::{parse_session, AppState};

const PROGRESS_INTERVAL: Duration = Duration::from_millis(150);

async fn client(state: &AppState, session_id: &str) -> AppResult<Arc<SftpClient>> {
    let sid = parse_session(session_id)?;
    state
        .sessions()
        .lock()
        .await
        .get(&sid)
        .ok_or(AppError::SessionNotFound)?
        .sftp
        .clone()
        .ok_or(AppError::Invalid("SFTP is not open for this tab".into()))
}

/// Throttled progress reporter that always emits the final snapshot.
pub(super) fn reporter(channel: Channel<TransferProgress>) -> impl FnMut(TransferProgress) {
    let mut last = Instant::now() - PROGRESS_INTERVAL;
    move |progress: TransferProgress| {
        let done = progress.total.is_some_and(|t| progress.transferred >= t);
        if done || last.elapsed() >= PROGRESS_INTERVAL {
            last = Instant::now();
            let _ = channel.send(progress);
        }
    }
}

/// Open the SFTP subsystem on an SSH tab (idempotent). Returns the home directory.
#[tauri::command]
pub async fn sftp_open(session_id: String, state: State<'_, AppState>) -> AppResult<String> {
    let sid = parse_session(&session_id)?;
    let ssh = {
        let sessions = state.sessions().lock().await;
        let entry = sessions.get(&sid).ok_or(AppError::SessionNotFound)?;
        if let Some(sftp) = &entry.sftp {
            return Ok(sftp.canonicalize(".").await?);
        }
        entry
            .ssh
            .clone()
            .ok_or(AppError::Unsupported("SFTP needs an SSH session".into()))?
    };
    let sftp = Arc::new(ssh.open_sftp().await?);
    let home = sftp.canonicalize(".").await?;
    let mut sessions = state.sessions().lock().await;
    let entry = sessions.get_mut(&sid).ok_or(AppError::SessionNotFound)?;
    entry.sftp.get_or_insert(sftp);
    Ok(home)
}

/// List a remote directory (folders first).
#[tauri::command]
pub async fn sftp_list(
    session_id: String,
    path: String,
    state: State<'_, AppState>,
) -> AppResult<Vec<RemoteEntry>> {
    let sftp = client(&state, &session_id).await?;
    let canonical = sftp.canonicalize(&path).await?;
    Ok(sftp.list_dir(&canonical).await?)
}

/// Resolve a remote path to its canonical absolute form.
#[tauri::command]
pub async fn sftp_realpath(
    session_id: String,
    path: String,
    state: State<'_, AppState>,
) -> AppResult<String> {
    Ok(client(&state, &session_id)
        .await?
        .canonicalize(&path)
        .await?)
}

/// Create a remote directory.
#[tauri::command]
pub async fn sftp_mkdir(
    session_id: String,
    path: String,
    state: State<'_, AppState>,
) -> AppResult<()> {
    Ok(client(&state, &session_id).await?.mkdir(&path).await?)
}

/// Make sure a remote directory exists (folder upload). Returns whether it is new.
#[tauri::command]
pub async fn sftp_ensure_dir(
    session_id: String,
    path: String,
    state: State<'_, AppState>,
) -> AppResult<bool> {
    Ok(client(&state, &session_id).await?.ensure_dir(&path).await?)
}

/// Create an empty remote file; an existing entry is never overwritten.
#[tauri::command]
pub async fn sftp_create_file(
    session_id: String,
    path: String,
    state: State<'_, AppState>,
) -> AppResult<()> {
    Ok(client(&state, &session_id)
        .await?
        .create_file(&path)
        .await?)
}

/// Read a small text file for the editor.
///
/// The content may hold passwords: it goes to the UI only, never into the log.
#[tauri::command]
pub async fn sftp_read_text_file(
    session_id: String,
    path: String,
    state: State<'_, AppState>,
) -> AppResult<RemoteText> {
    Ok(client(&state, &session_id)
        .await?
        .read_text_file(&path)
        .await?)
}

/// Save the editor's text with the chosen line ending.
///
/// `expected` is the version the editor knows; when the server has another one,
/// nothing is written (`file_modified`). Without it the file is overwritten.
///
/// The content may hold passwords: it goes to the server only, never into the log.
#[tauri::command]
pub async fn sftp_write_text_file(
    session_id: String,
    path: String,
    content: String,
    line_ending: LineEnding,
    expected: Option<String>,
    state: State<'_, AppState>,
) -> AppResult<SavedText> {
    Ok(client(&state, &session_id)
        .await?
        .write_text_file(&path, &content, line_ending, expected.as_deref())
        .await?)
}

/// Save the editor's text as root through `sudo`.
///
/// Neither the content nor the password may ever reach the log.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn sftp_sudo_write_text_file(
    session_id: String,
    path: String,
    content: String,
    line_ending: LineEnding,
    expected: Option<String>,
    password: Option<String>,
    state: State<'_, AppState>,
) -> AppResult<SavedText> {
    let password = password.map(Zeroizing::new);
    let sid = parse_session(&session_id)?;
    let ssh = state
        .sessions()
        .lock()
        .await
        .get(&sid)
        .and_then(|entry| entry.ssh.clone())
        .ok_or(AppError::SessionNotFound)?;
    let sftp = client(&state, &session_id).await?;
    Ok(ssh
        .sudo_write_text_file(
            &sftp,
            &path,
            &content,
            line_ending,
            expected.as_deref(),
            password.as_ref().map(|p| p.as_str()),
        )
        .await?)
}

/// What a remote path is; links are followed.
#[tauri::command]
pub async fn sftp_stat(
    session_id: String,
    path: String,
    state: State<'_, AppState>,
) -> AppResult<RemoteStat> {
    Ok(client(&state, &session_id).await?.stat(&path).await?)
}

/// Rename / move a remote entry.
#[tauri::command]
pub async fn sftp_rename(
    session_id: String,
    from: String,
    to: String,
    state: State<'_, AppState>,
) -> AppResult<()> {
    Ok(client(&state, &session_id)
        .await?
        .rename(&from, &to)
        .await?)
}

/// Delete a remote file or (empty) directory.
#[tauri::command]
pub async fn sftp_remove(
    session_id: String,
    path: String,
    is_dir: bool,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let sftp = client(&state, &session_id).await?;
    if is_dir {
        sftp.remove_dir(&path).await?;
    } else {
        sftp.remove_file(&path).await?;
    }
    Ok(())
}

/// Stop a running upload or download and delete what it wrote so far.
#[tauri::command]
pub fn sftp_cancel(transfer_id: String, state: State<'_, AppState>) {
    state.cancel_transfer(transfer_id);
}

/// Download a remote file to a local path chosen by the user.
#[tauri::command]
pub async fn sftp_download(
    session_id: String,
    remote: String,
    local: String,
    transfer_id: String,
    on_progress: Channel<TransferProgress>,
    state: State<'_, AppState>,
) -> AppResult<u64> {
    let transfer = state.start_transfer(transfer_id);
    let sftp = client(&state, &session_id).await?;
    let local = PathBuf::from(local);
    Ok(sftp
        .download_file(&remote, &local, &transfer.cancel, reporter(on_progress))
        .await?)
}

/// Upload a local file into a remote directory, keeping its file name.
#[tauri::command]
pub async fn sftp_upload(
    session_id: String,
    local: String,
    remote_dir: String,
    transfer_id: String,
    on_progress: Channel<TransferProgress>,
    state: State<'_, AppState>,
) -> AppResult<u64> {
    let transfer = state.start_transfer(transfer_id);
    let sftp = client(&state, &session_id).await?;
    let local = PathBuf::from(local);
    let name = local
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or(AppError::Invalid("local path has no file name".into()))?;
    if local.is_dir() {
        return Err(AppError::Unsupported("folder upload".into()));
    }
    let remote = join_remote_path(&remote_dir, name);
    Ok(sftp
        .upload_file(&local, &remote, &transfer.cancel, reporter(on_progress))
        .await?)
}

/// Copy a file from the server of one tab into a folder of another tab's server.
/// The data passes through this computer's memory and is never written to disk.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn sftp_copy(
    session_id: String,
    source: String,
    target_session_id: String,
    target_dir: String,
    name: String,
    transfer_id: String,
    on_progress: Channel<TransferProgress>,
    state: State<'_, AppState>,
) -> AppResult<u64> {
    check_entry_name(&name)?;
    let transfer = state.start_transfer(transfer_id);
    let from = client(&state, &session_id).await?;
    let to = client(&state, &target_session_id).await?;
    Ok(from
        .copy_file(
            &source,
            &to,
            &join_remote_path(&target_dir, &name),
            &transfer.cancel,
            reporter(on_progress),
        )
        .await?)
}

/// A name must stay in its folder. Unlike for new files, a backslash is fine:
/// Linux servers have such files.
fn check_entry_name(name: &str) -> AppResult<()> {
    if name.is_empty() || name.contains(['/', '\0']) || name == "." || name == ".." {
        return Err(AppError::Invalid("bad file name".into()));
    }
    Ok(())
}

/// Decode an `encodeURIComponent` string (header values must be ASCII).
fn uri_decode(raw: &str) -> AppResult<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = raw
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
                .ok_or_else(|| AppError::Invalid("bad percent-encoding".into()))?;
            out.push(hex);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| AppError::Invalid("path is not UTF-8".into()))
}

/// Upload one chunk of a file dropped from the OS (HTML5 `File`).
///
/// The raw request body is the chunk; headers carry `x-session`, `x-dir`,
/// `x-name`, `x-transfer` (URI-encoded) and `x-append` (`1` for every chunk after
/// the first).
#[tauri::command]
pub async fn sftp_write_chunk(
    request: tauri::ipc::Request<'_>,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let tauri::ipc::InvokeBody::Raw(data) = request.body() else {
        return Err(AppError::Invalid("expected a binary body".into()));
    };
    let header = |name: &str| -> AppResult<String> {
        let value = request
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| AppError::Invalid(format!("missing header {name}")))?;
        uri_decode(value)
    };
    let session_id = header("x-session")?;
    let dir = header("x-dir")?;
    let name = header("x-name")?;
    check_entry_name(&name)?;
    let append = header("x-append")? == "1";
    let transfer = state.start_transfer(header("x-transfer")?);
    let sftp = client(&state, &session_id).await?;
    sftp.write_chunk(
        &join_remote_path(&dir, &name),
        data,
        append,
        &transfer.cancel,
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod chunk_tests {
    use super::{check_entry_name, uri_decode};

    #[test]
    fn names_stay_in_their_folder() {
        for good in ["a", "a\\b", "..."] {
            assert!(check_entry_name(good).is_ok(), "{good}");
        }
        for bad in ["", ".", "..", "../x", "a/b", "a\0"] {
            assert!(check_entry_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn decodes_uri_components() {
        assert_eq!(uri_decode("a%20b%2Fc").unwrap(), "a b/c");
        assert_eq!(uri_decode("%C3%A7%C4%B1").unwrap(), "çı");
        assert!(uri_decode("%zz").is_err());
        assert!(uri_decode("%C3").is_err());
    }
}
