//! SFTP file manager commands, multiplexed over a tab's existing SSH session.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustremote_proto_ssh::sftp::join_remote_path;
use rustremote_proto_ssh::{
    transfer, AccessChange, AccessInfo, AccessResult, LineEnding, Partial, ProtoSshError,
    RemoteEntry, RemoteStat, RemoteText, SavedText, SftpClient, SshSession, TransferControl,
    TransferProgress,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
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

async fn ssh(state: &AppState, session_id: &str) -> AppResult<Arc<SshSession>> {
    let sid = parse_session(session_id)?;
    let sessions = state.sessions().lock().await;
    let entry = sessions.get(&sid).ok_or(AppError::SessionNotFound)?;
    entry.ssh.clone().ok_or(AppError::SessionNotFound)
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
    let ssh = ssh(&state, &session_id).await?;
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

/// Which file of which transfer in the UI's queue a command works on.
#[derive(Debug, Deserialize)]
pub struct QueuedFile {
    /// The transfer; it is paused and ended as a whole.
    job: String,
    /// Name of the file within it, the same at every attempt.
    part: String,
}

/// Run one file of a queued transfer, going on where an earlier attempt lost its
/// connection. `target`: the server that is written to, if it is one.
async fn run_file<T>(
    state: &AppState,
    file: QueuedFile,
    transfer_id: String,
    target: Option<&SftpClient>,
    work: impl AsyncFnOnce(&TransferControl, &mut Option<Partial>) -> Result<T, ProtoSshError>,
) -> AppResult<T> {
    let transfer = state.start_transfer(transfer_id);
    let (control, mut partial) = state.sftp_control(&file.job, &file.part, &transfer.cancel);
    let result = work(&control, &mut partial).await;
    if let Some(partial) = partial {
        if let Some(partial) = state.keep_partial(&file.job, file.part, partial) {
            discard(partial, target).await;
        }
    }
    Ok(result?)
}

async fn discard(partial: Partial, target: Option<&SftpClient>) {
    match target {
        Some(target) => target.discard(partial).await,
        None if !partial.is_remote() => transfer::discard_local(partial).await,
        None => {}
    }
}

/// Hold back a transfer of the queue, or let it go on.
#[tauri::command]
pub fn sftp_pause(job: String, paused: bool, state: State<'_, AppState>) {
    state.pause_sftp_job(job, paused);
}

/// Forget a transfer of the queue and delete what it left unfinished.
/// `session_id`: connection to the server that was written to, if there is one.
#[tauri::command]
pub async fn sftp_end_job(
    job: String,
    session_id: Option<String>,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let left = state.end_sftp_job(&job);
    if left.is_empty() {
        return Ok(());
    }
    let target = match session_id {
        Some(id) => client(&state, &id).await.ok(),
        None => None,
    };
    for partial in left {
        discard(partial, target.as_deref()).await;
    }
    Ok(())
}

/// Speed of all SFTP transfers together, in KB per second (`0` = no limit).
#[tauri::command]
pub fn sftp_speed_limit(kb: u32, state: State<'_, AppState>) {
    state.sftp_speed().set(u64::from(kb) * 1024);
}

/// Download a remote file to a local path chosen by the user.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn sftp_download(
    session_id: String,
    remote: String,
    local: String,
    file: QueuedFile,
    transfer_id: String,
    on_progress: Channel<TransferProgress>,
    state: State<'_, AppState>,
) -> AppResult<u64> {
    let sftp = client(&state, &session_id).await?;
    let local = PathBuf::from(local);
    run_file(&state, file, transfer_id, None, async |control, partial| {
        let progress = reporter(on_progress);
        sftp.download_file(&remote, &local, control, partial, progress)
            .await
    })
    .await
}

/// Upload a local file into a remote directory, keeping its file name.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn sftp_upload(
    session_id: String,
    local: String,
    remote_dir: String,
    file: QueuedFile,
    transfer_id: String,
    on_progress: Channel<TransferProgress>,
    state: State<'_, AppState>,
) -> AppResult<u64> {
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
    let target = Some(&*sftp);
    run_file(
        &state,
        file,
        transfer_id,
        target,
        async |control, partial| {
            let progress = reporter(on_progress);
            sftp.upload_file(&local, &remote, control, partial, progress)
                .await
        },
    )
    .await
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
    file: QueuedFile,
    transfer_id: String,
    on_progress: Channel<TransferProgress>,
    state: State<'_, AppState>,
) -> AppResult<u64> {
    check_entry_name(&name)?;
    let from = client(&state, &session_id).await?;
    let to = client(&state, &target_session_id).await?;
    let path = join_remote_path(&target_dir, &name);
    let target = Some(&*to);
    run_file(
        &state,
        file,
        transfer_id,
        target,
        async |control, partial| {
            let progress = reporter(on_progress);
            from.copy_file(&source, &to, &path, control, partial, progress)
                .await
        },
    )
    .await
}

/// The folder the terminal of the tab is in; none where it cannot be told.
#[tauri::command]
pub async fn sftp_terminal_dir(
    session_id: String,
    state: State<'_, AppState>,
) -> AppResult<Option<String>> {
    Ok(client(&state, &session_id).await?.terminal_dir().await)
}

/// Permissions and owners of files, with the accounts of the server.
#[tauri::command]
pub async fn sftp_access(
    session_id: String,
    paths: Vec<String>,
    state: State<'_, AppState>,
) -> AppResult<AccessInfo> {
    let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
    Ok(client(&state, &session_id).await?.access(&paths).await?)
}

/// Change permissions and owners with the rights of the login.
#[tauri::command]
pub async fn sftp_set_access(
    session_id: String,
    paths: Vec<String>,
    change: AccessChange,
    transfer_id: String,
    on_progress: Channel<TransferProgress>,
    state: State<'_, AppState>,
) -> AppResult<AccessResult> {
    let transfer = state.start_transfer(transfer_id);
    let sftp = client(&state, &session_id).await?;
    let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
    let mut report = reporter(on_progress);
    let count = |done: usize, total: usize| {
        report(TransferProgress {
            transferred: done as u64,
            total: Some(total as u64),
        });
    };
    Ok(sftp
        .set_access(&paths, &change, &transfer.cancel, count)
        .await?)
}

/// Change permissions and owners as root through `sudo`.
///
/// The password may never reach the log.
#[tauri::command]
pub async fn sftp_sudo_set_access(
    session_id: String,
    paths: Vec<String>,
    change: AccessChange,
    password: Option<String>,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let password = password.map(Zeroizing::new);
    let ssh = ssh(&state, &session_id).await?;
    let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
    let password = password.as_ref().map(|p| p.as_str());
    Ok(ssh.sudo_set_access(&paths, &change, password).await?)
}

fn hex(hash: Sha256) -> String {
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// SHA-256 of a file, to compare the content of two files. Without a session it
/// is a file of this computer.
#[tauri::command]
pub async fn sftp_hash(
    session_id: Option<String>,
    path: String,
    transfer_id: String,
    state: State<'_, AppState>,
) -> AppResult<String> {
    let transfer = state.start_transfer(transfer_id);
    let mut hash = Sha256::new();
    let Some(id) = session_id else {
        let cancel = transfer.cancel.clone();
        return super::local::blocking(move || {
            super::local::read_all(path.as_ref(), &cancel, |data| hash.update(data))?;
            Ok(hex(hash))
        })
        .await;
    };
    let sftp = client(&state, &id).await?;
    let control = TransferControl {
        cancel: transfer.cancel.clone(),
        limit: state.sftp_speed().clone(),
        ..TransferControl::default()
    };
    sftp.read_all(&path, &control, |data| hash.update(data))
        .await?;
    Ok(hex(hash))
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

/// The part of a dropped file within its transfer, empty for a single file.
/// On Windows a header without a value was reported to get lost on the way here, so
/// a missing one means the same.
fn chunk_part(headers: &tauri::http::HeaderMap) -> AppResult<String> {
    let Some(value) = headers.get("x-part") else {
        return Ok(String::new());
    };
    let value = value
        .to_str()
        .map_err(|_| AppError::Invalid("bad header x-part".into()))?;
    uri_decode(value)
}

/// Upload one chunk of a file dropped from the OS (HTML5 `File`).
///
/// The raw request body is the chunk; headers carry `x-session`, `x-dir`,
/// `x-name`, `x-transfer`, `x-job`, `x-part` (URI-encoded) and `x-offset`.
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
    let offset: u64 = header("x-offset")?
        .parse()
        .map_err(|_| AppError::Invalid("bad offset".into()))?;
    let file = QueuedFile {
        job: header("x-job")?,
        part: chunk_part(request.headers())?,
    };
    let sftp = client(&state, &session_id).await?;
    let path = join_remote_path(&dir, &name);
    let id = header("x-transfer")?;
    let target = Some(&*sftp);
    run_file(&state, file, id, target, async |control, partial| {
        let written = sftp.write_chunk(&path, data, offset, control).await;
        *partial = match written {
            Err(ProtoSshError::Disconnected) => {
                Some(Partial::of_chunks(&path, offset + data.len() as u64))
            }
            _ => None,
        };
        written
    })
    .await
}

#[cfg(test)]
mod chunk_tests {
    use super::{check_entry_name, chunk_part, uri_decode};
    use tauri::http::{HeaderMap, HeaderValue};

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
    fn missing_part_is_a_single_file() {
        let mut headers = HeaderMap::new();
        assert_eq!(chunk_part(&headers).unwrap(), "");
        headers.insert("x-part", HeaderValue::from_static(""));
        assert_eq!(chunk_part(&headers).unwrap(), "");
        headers.insert("x-part", HeaderValue::from_static("folder%2Fa%20b.txt"));
        assert_eq!(chunk_part(&headers).unwrap(), "folder/a b.txt");
        headers.insert("x-part", HeaderValue::from_static("%zz"));
        assert!(chunk_part(&headers).is_err());
        headers.insert("x-part", HeaderValue::from_bytes(&[0xff]).unwrap());
        assert!(chunk_part(&headers).is_err());
    }

    #[test]
    fn decodes_uri_components() {
        assert_eq!(uri_decode("a%20b%2Fc").unwrap(), "a b/c");
        assert_eq!(uri_decode("%C3%A7%C4%B1").unwrap(), "çı");
        assert!(uri_decode("%zz").is_err());
        assert!(uri_decode("%C3").is_err());
    }
}
