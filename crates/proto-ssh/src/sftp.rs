//! Multiplexed SFTP client backed by `russh-sftp` over an existing SSH channel.

use std::fmt;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use russh_sftp::client::fs::File;
use russh_sftp::client::{error::Error as SftpError, Config, SftpSession};
use russh_sftp::protocol::{OpenFlags, StatusCode};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeekExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::watch;

use crate::error::{ProtoSshError, Result};

const TRANSFER_CHUNK_SIZE: usize = 32 * 1024;
/// Longest wait for the answer to one request. A transfer keeps up to 16 blocks
/// (4 MB with OpenSSH) on their way and the last one has to wait for the others,
/// so the 10 s default of `russh-sftp` breaks transfers on slow lines. A dead
/// connection is found by the SSH keepalive.
const REQUEST_TIMEOUT_SECS: u64 = 120;
/// Longest wait for the server to close and delete the rest of a cancelled upload.
const CLEANUP_TIMEOUT: Duration = Duration::from_secs(8);

/// Stops a running transfer from another task. Clones share the same state.
#[derive(Debug, Clone)]
pub struct CancelFlag(Arc<watch::Sender<bool>>);

impl Default for CancelFlag {
    fn default() -> Self {
        Self(Arc::new(watch::Sender::new(false)))
    }
}

impl CancelFlag {
    /// Stop every transfer that uses this flag.
    pub fn cancel(&self) {
        self.0.send_replace(true);
    }

    /// Whether [`cancel`](Self::cancel) was called.
    pub fn is_cancelled(&self) -> bool {
        *self.0.borrow()
    }

    /// Resolves once the flag is cancelled.
    async fn cancelled(&self) {
        // Cannot fail: `self` keeps the sender alive.
        let _ = self.0.subscribe().wait_for(|stop| *stop).await;
    }

    /// Run `work` until it is done or the flag is cancelled.
    async fn guard<T>(&self, work: impl std::future::Future<Output = Result<T>>) -> Result<T> {
        tokio::select! {
            biased;
            () = self.cancelled() => Err(ProtoSshError::Cancelled),
            result = work => result,
        }
    }
}

/// Metadata for a single remote directory entry returned by [`SftpClient::list_dir`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteEntry {
    /// Entry filename without parent directory prefix.
    pub name: String,
    /// Full joined POSIX remote path.
    pub path: String,
    /// Whether this entry is a directory.
    pub is_dir: bool,
    /// Whether this entry is a symbolic link.
    pub is_symlink: bool,
    /// File size in bytes (`0` if omitted by the server).
    pub size: u64,
    /// Modification timestamp as Unix seconds, if reported.
    pub modified_unix: Option<u64>,
    /// POSIX permission bits, if reported.
    pub permissions: Option<u32>,
}

/// Progress snapshot reported during streaming SFTP uploads and downloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferProgress {
    /// Bytes transferred so far.
    pub transferred: u64,
    /// Expected total byte count when known.
    pub total: Option<u64>,
}

/// Join a POSIX remote directory path with a child entry name cleanly.
pub fn join_remote_path(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else if dir == "/" {
        format!("/{name}")
    } else if dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}/{name}")
    }
}

/// Check that `name` names one entry of a folder: not empty, not `.` or `..`,
/// without a path separator of either kind and without a NUL character.
pub fn validate_file_name(name: &str) -> Result<()> {
    let bad =
        name.trim().is_empty() || matches!(name, "." | "..") || name.contains(['/', '\\', '\0']);
    if bad {
        return Err(ProtoSshError::InvalidFileName);
    }
    Ok(())
}

/// Sort directory entries with folders first, then case-insensitive name ascending.
pub fn sort_entries(entries: &mut [RemoteEntry]) {
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

/// Create a new, not yet existing `<name>.part` file next to `target`.
async fn create_part(target: &Path) -> Result<(PathBuf, tokio::fs::File)> {
    let mut n = 1u32;
    loop {
        let mut name = target.file_name().unwrap_or_default().to_owned();
        name.push(".part");
        if n > 1 {
            name.push(n.to_string());
        }
        let path = target.with_file_name(name);
        let opened = tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .await;
        match opened {
            Ok(file) => return Ok((path, file)),
            Err(err) if err.kind() == ErrorKind::AlreadyExists && n < 100 => n += 1,
            Err(err) => return Err(err.into()),
        }
    }
}

/// High-level SFTP operations running over a multiplexed SSH subsystem channel.
pub struct SftpClient {
    session: SftpSession,
}

impl fmt::Debug for SftpClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SftpClient").finish_non_exhaustive()
    }
}

impl SftpClient {
    /// Initialize an SFTP client over an opened SSH subsystem stream.
    pub async fn from_stream<S>(stream: S) -> Result<Self>
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let config = Config {
            request_timeout_secs: REQUEST_TIMEOUT_SECS,
            ..Config::default()
        };
        let session = SftpSession::new_with_config(stream, config)
            .await
            .map_err(|err| ProtoSshError::Sftp(err.to_string()))?;
        Ok(Self { session })
    }

    /// Resolve a remote path (such as `"."`) to its canonical absolute path.
    pub async fn canonicalize(&self, path: &str) -> Result<String> {
        self.session
            .canonicalize(path)
            .await
            .map_err(|err| ProtoSshError::Sftp(err.to_string()))
    }

    /// List entries inside a remote directory (excluding `"."` and `".."`), sorted folders-first.
    pub async fn list_dir(&self, path: &str) -> Result<Vec<RemoteEntry>> {
        let dir = self
            .session
            .read_dir(path)
            .await
            .map_err(|err| ProtoSshError::Sftp(err.to_string()))?;

        let mut entries = Vec::new();
        for item in dir {
            let name = item.file_name();
            if name == "." || name == ".." {
                continue;
            }
            let meta = item.metadata();
            let entry_path = join_remote_path(path, &name);
            entries.push(RemoteEntry {
                name,
                path: entry_path,
                is_dir: meta.is_dir(),
                is_symlink: meta.is_symlink(),
                size: meta.size.unwrap_or(0),
                modified_unix: meta.mtime.map(u64::from),
                permissions: meta.permissions,
            });
        }

        sort_entries(&mut entries);
        Ok(entries)
    }

    /// Create a new remote directory.
    pub async fn mkdir(&self, path: &str) -> Result<()> {
        self.session
            .create_dir(path)
            .await
            .map_err(|err| ProtoSshError::Sftp(err.to_string()))
    }

    /// Create an empty remote file; fails if anything has that name already.
    ///
    /// The server is asked to create the file exclusively and never to
    /// truncate, so an existing file keeps its content in every case.
    pub async fn create_file(&self, path: &str) -> Result<()> {
        validate_file_name(path.rsplit('/').next().unwrap_or_default())?;
        // Asked first as well: a server that ignores the exclusive flag would
        // open the existing file and report success.
        if self.entry_exists(path).await {
            return Err(ProtoSshError::AlreadyExists);
        }
        let flags = OpenFlags::CREATE | OpenFlags::EXCLUDE | OpenFlags::WRITE;
        match self.session.open_with_flags(path, flags).await {
            Ok(mut file) => {
                let _ = file.shutdown().await;
                Ok(())
            }
            Err(SftpError::Status(status))
                if status.status_code == StatusCode::PermissionDenied =>
            {
                Err(ProtoSshError::PermissionDenied)
            }
            // SFTP 3 has no code for "exists", servers answer with a plain failure.
            Err(SftpError::Status(_)) if self.entry_exists(path).await => {
                Err(ProtoSshError::AlreadyExists)
            }
            Err(err) => Err(ProtoSshError::Sftp(err.to_string())),
        }
    }

    /// Whether something has this name; a dangling symlink counts too.
    async fn entry_exists(&self, path: &str) -> bool {
        self.session.symlink_metadata(path).await.is_ok()
    }

    /// Rename or move a remote file or directory.
    pub async fn rename(&self, from: &str, to: &str) -> Result<()> {
        self.session
            .rename(from, to)
            .await
            .map_err(|err| ProtoSshError::Sftp(err.to_string()))
    }

    /// Delete a remote file.
    pub async fn remove_file(&self, path: &str) -> Result<()> {
        self.session
            .remove_file(path)
            .await
            .map_err(|err| ProtoSshError::Sftp(err.to_string()))
    }

    /// Delete an empty remote directory.
    pub async fn remove_dir(&self, path: &str) -> Result<()> {
        self.session
            .remove_dir(path)
            .await
            .map_err(|err| ProtoSshError::Sftp(err.to_string()))
    }

    /// Write one chunk of a file being uploaded piecewise (e.g. from a browser
    /// `File`). The first chunk (`append == false`) creates/truncates the file;
    /// later chunks are appended. Cancelling deletes what was uploaded so far.
    pub async fn write_chunk(
        &self,
        remote_path: &str,
        data: &[u8],
        append: bool,
        cancel: &CancelFlag,
    ) -> Result<()> {
        if cancel.is_cancelled() {
            // Without `append` nothing was uploaded yet: a file there is not ours.
            if append {
                self.discard_upload(remote_path, None).await;
            }
            return Err(ProtoSshError::Cancelled);
        }
        let flags = if append {
            OpenFlags::WRITE | OpenFlags::APPEND
        } else {
            OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::WRITE
        };
        let mut remote = self
            .session
            .open_with_flags(remote_path, flags)
            .await
            .map_err(|err| ProtoSshError::Sftp(err.to_string()))?;
        let written = cancel
            .guard(async {
                if append {
                    // Some servers ignore APPEND; position at the current end explicitly.
                    let len = remote
                        .metadata()
                        .await
                        .map_err(|err| ProtoSshError::Sftp(err.to_string()))?
                        .size
                        .unwrap_or(0);
                    remote.seek(std::io::SeekFrom::Start(len)).await?;
                }
                remote.write_all(data).await?;
                remote.flush().await?;
                Ok(())
            })
            .await;
        if matches!(written, Err(ProtoSshError::Cancelled)) {
            self.discard_upload(remote_path, Some(remote)).await;
            return written;
        }
        written?;
        let _ = remote.shutdown().await;
        Ok(())
    }

    /// Delete a partly uploaded file. Best effort: the connection may be gone.
    async fn discard_upload(&self, remote_path: &str, file: Option<File>) {
        let cleanup = async {
            // Closed first: Windows servers refuse to delete an open file.
            if let Some(mut file) = file {
                let _ = file.shutdown().await;
            }
            self.session.remove_file(remote_path).await
        };
        match tokio::time::timeout(CLEANUP_TIMEOUT, cleanup).await {
            Ok(Ok(())) => {}
            Ok(Err(err)) => tracing::warn!("sftp: partial upload was not deleted: {err}"),
            Err(_) => tracing::warn!("sftp: partial upload was not deleted: timed out"),
        }
    }

    /// Stream bytes from `reader` to `remote_path`, invoking `on_progress` after each chunk.
    /// Cancelling deletes the partly written remote file.
    pub async fn upload_stream<R, F>(
        &self,
        remote_path: &str,
        reader: &mut R,
        total_size: Option<u64>,
        cancel: &CancelFlag,
        mut on_progress: F,
    ) -> Result<u64>
    where
        R: AsyncRead + Unpin,
        F: FnMut(TransferProgress),
    {
        if cancel.is_cancelled() {
            return Err(ProtoSshError::Cancelled);
        }
        let mut remote = self
            .session
            .create(remote_path)
            .await
            .map_err(|err| ProtoSshError::Sftp(err.to_string()))?;

        let mut buf = vec![0u8; TRANSFER_CHUNK_SIZE];
        let mut transferred: u64 = 0;

        let copied = cancel
            .guard(async {
                loop {
                    let n = reader.read(&mut buf).await?;
                    if n == 0 {
                        break;
                    }
                    remote.write_all(&buf[..n]).await?;
                    transferred = transferred.saturating_add(n as u64);
                    on_progress(TransferProgress {
                        transferred,
                        total: total_size,
                    });
                }
                remote.flush().await?;
                Ok(())
            })
            .await;
        if matches!(copied, Err(ProtoSshError::Cancelled)) {
            self.discard_upload(remote_path, Some(remote)).await;
            return Err(ProtoSshError::Cancelled);
        }
        copied?;
        let _ = remote.shutdown().await;
        Ok(transferred)
    }

    /// Stream bytes from `remote_path` into `writer`, invoking `on_progress` after each chunk.
    pub async fn download_stream<W, F>(
        &self,
        remote_path: &str,
        writer: &mut W,
        mut on_progress: F,
    ) -> Result<u64>
    where
        W: AsyncWrite + Unpin,
        F: FnMut(TransferProgress),
    {
        let total_size = self
            .session
            .metadata(remote_path)
            .await
            .ok()
            .and_then(|m| m.size);

        let mut remote = self
            .session
            .open(remote_path)
            .await
            .map_err(|err| ProtoSshError::Sftp(err.to_string()))?;

        let mut buf = vec![0u8; TRANSFER_CHUNK_SIZE];
        let mut transferred: u64 = 0;

        loop {
            let n = remote.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            writer.write_all(&buf[..n]).await?;
            transferred = transferred.saturating_add(n as u64);
            on_progress(TransferProgress {
                transferred,
                total: total_size,
            });
        }

        writer.flush().await?;
        let _ = remote.shutdown().await;
        Ok(transferred)
    }

    /// Upload a local file to `remote_path` with progress callbacks.
    pub async fn upload_file<F>(
        &self,
        local_path: &Path,
        remote_path: &str,
        cancel: &CancelFlag,
        on_progress: F,
    ) -> Result<u64>
    where
        F: FnMut(TransferProgress),
    {
        let mut file = tokio::fs::File::open(local_path).await?;
        let total_size = file.metadata().await.ok().map(|m| m.len());
        self.upload_stream(remote_path, &mut file, total_size, cancel, on_progress)
            .await
    }

    /// Download `remote_path` to a local file with progress callbacks.
    ///
    /// The data goes to a `.part` file next to `local_path` first, so a stopped
    /// or failed download leaves neither a broken file nor a lost old one.
    pub async fn download_file<F>(
        &self,
        remote_path: &str,
        local_path: &Path,
        cancel: &CancelFlag,
        on_progress: F,
    ) -> Result<u64>
    where
        F: FnMut(TransferProgress),
    {
        let (part, mut file) = create_part(local_path).await?;
        let mut result = cancel
            .guard(self.download_stream(remote_path, &mut file, on_progress))
            .await;
        // Waits for writes still running on the blocking pool, then closes the file.
        drop(file.into_std().await);
        if result.is_ok() {
            if let Err(err) = tokio::fs::rename(&part, local_path).await {
                result = Err(err.into());
            }
        }
        if result.is_err() {
            let _ = tokio::fs::remove_file(&part).await;
        }
        result
    }

    /// Close the SFTP subsystem channel (does not disconnect the parent SSH session).
    pub async fn close(&self) -> Result<()> {
        self.session
            .close()
            .await
            .map_err(|err| ProtoSshError::Sftp(err.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        join_remote_path, sort_entries, validate_file_name, CancelFlag, RemoteEntry, SftpClient,
    };
    use crate::error::ProtoSshError;
    use russh_sftp::protocol::{
        Attrs, Data, FileAttributes, Handle, OpenFlags, SftpHandle, Status, StatusCode,
    };
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    type Files = Arc<Mutex<HashMap<String, Vec<u8>>>>;

    /// In-memory SFTP server; a file handle is its path.
    struct MemoryServer(Files);

    fn path(handle: &SftpHandle) -> String {
        String::from_utf8_lossy(handle.as_bytes()).into_owned()
    }

    fn ok(id: u32) -> Status {
        Status {
            id,
            status_code: StatusCode::Ok,
            error_message: String::new(),
            language_tag: String::new(),
        }
    }

    impl MemoryServer {
        fn attrs(&self, id: u32, name: &str) -> Result<Attrs, StatusCode> {
            let files = self.0.lock().unwrap();
            let data = files.get(name).ok_or(StatusCode::NoSuchFile)?;
            let mut attrs = FileAttributes::empty();
            attrs.size = Some(data.len() as u64);
            Ok(Attrs { id, attrs })
        }
    }

    impl russh_sftp::server::Handler for MemoryServer {
        type Error = StatusCode;

        fn unimplemented(&self) -> StatusCode {
            StatusCode::OpUnsupported
        }

        async fn open(
            &mut self,
            id: u32,
            filename: String,
            flags: OpenFlags,
            _: FileAttributes,
        ) -> Result<Handle, StatusCode> {
            let mut files = self.0.lock().unwrap();
            if filename.starts_with("/locked/") {
                return Err(StatusCode::PermissionDenied);
            }
            // As OpenSSH does: a plain failure. "/late" appears between the
            // client's own check and this request.
            if flags.contains(OpenFlags::EXCLUDE) {
                if filename == "/late" {
                    files.insert(filename.clone(), b"theirs".to_vec());
                }
                if files.contains_key(&filename) {
                    return Err(StatusCode::Failure);
                }
            }
            if flags.contains(OpenFlags::CREATE) {
                let file = files.entry(filename.clone()).or_default();
                if flags.contains(OpenFlags::TRUNCATE) {
                    file.clear();
                }
            } else if !files.contains_key(&filename) {
                return Err(StatusCode::NoSuchFile);
            }
            Ok(Handle {
                id,
                handle: filename.into(),
            })
        }

        async fn close(&mut self, id: u32, _: SftpHandle) -> Result<Status, StatusCode> {
            Ok(ok(id))
        }

        async fn write(
            &mut self,
            id: u32,
            handle: SftpHandle,
            offset: u64,
            data: Vec<u8>,
        ) -> Result<Status, StatusCode> {
            // Slow enough that a transfer is still running when it is cancelled.
            tokio::time::sleep(Duration::from_millis(2)).await;
            let mut files = self.0.lock().unwrap();
            let file = files.get_mut(&path(&handle)).ok_or(StatusCode::Failure)?;
            let start = usize::try_from(offset).unwrap();
            file.resize(file.len().max(start + data.len()), 0);
            file[start..start + data.len()].copy_from_slice(&data);
            Ok(ok(id))
        }

        async fn read(
            &mut self,
            id: u32,
            handle: SftpHandle,
            offset: u64,
            len: u32,
        ) -> Result<Data, StatusCode> {
            tokio::time::sleep(Duration::from_millis(2)).await;
            let files = self.0.lock().unwrap();
            let file = files.get(&path(&handle)).ok_or(StatusCode::Failure)?;
            let start = usize::try_from(offset).unwrap();
            if start >= file.len() {
                return Err(StatusCode::Eof);
            }
            let end = file.len().min(start + (len as usize).min(32 * 1024));
            Ok(Data {
                id,
                data: file[start..end].to_vec(),
            })
        }

        async fn fstat(&mut self, id: u32, handle: SftpHandle) -> Result<Attrs, StatusCode> {
            self.attrs(id, &path(&handle))
        }

        async fn stat(&mut self, id: u32, name: String) -> Result<Attrs, StatusCode> {
            self.attrs(id, &name)
        }

        async fn lstat(&mut self, id: u32, name: String) -> Result<Attrs, StatusCode> {
            self.attrs(id, &name)
        }

        async fn remove(&mut self, id: u32, name: String) -> Result<Status, StatusCode> {
            let removed = self.0.lock().unwrap().remove(&name);
            removed.map(|_| ok(id)).ok_or(StatusCode::NoSuchFile)
        }
    }

    async fn memory_client() -> (SftpClient, Files) {
        let files = Files::default();
        let (ours, theirs) = tokio::io::duplex(256 * 1024);
        russh_sftp::server::run(theirs, MemoryServer(files.clone())).await;
        (SftpClient::from_stream(ours).await.unwrap(), files)
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("rustremote-sftp-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[tokio::test]
    async fn cancelled_upload_deletes_the_partial_file_and_keeps_the_session() {
        let (client, files) = memory_client().await;
        let cancel = CancelFlag::default();
        let stop = cancel.clone();
        let mut endless = tokio::io::repeat(7);
        let result = client
            .upload_stream("/big.bin", &mut endless, None, &cancel, |p| {
                if p.transferred >= 512 * 1024 {
                    stop.cancel();
                }
            })
            .await;
        assert!(matches!(result, Err(ProtoSshError::Cancelled)));
        assert!(files.lock().unwrap().is_empty());

        let mut small: &[u8] = b"next one";
        let sent = client
            .upload_stream("/ok.txt", &mut small, None, &CancelFlag::default(), |_| {})
            .await;
        assert_eq!(sent.unwrap(), 8);
        assert_eq!(files.lock().unwrap()["/ok.txt"], b"next one");
    }

    #[test]
    fn file_names_must_name_one_entry() {
        for good in ["notes.txt", ".env", "...", "a b", "şema.sql"] {
            assert!(validate_file_name(good).is_ok(), "{good}");
        }
        for bad in ["", "  ", ".", "..", "a/b", "/", "a\\b", "a\0b"] {
            assert!(
                matches!(validate_file_name(bad), Err(ProtoSshError::InvalidFileName)),
                "{bad:?}"
            );
        }
    }

    #[tokio::test]
    async fn create_file_makes_an_empty_file() {
        let (client, files) = memory_client().await;
        client.create_file("/dir/new.txt").await.unwrap();
        assert_eq!(files.lock().unwrap()["/dir/new.txt"], b"");
    }

    #[tokio::test]
    async fn create_file_never_touches_an_existing_one() {
        let (client, files) = memory_client().await;
        files.lock().unwrap().insert("/old".into(), b"old".to_vec());
        let seen = client.create_file("/old").await;
        assert!(matches!(seen, Err(ProtoSshError::AlreadyExists)));
        assert_eq!(files.lock().unwrap()["/old"], b"old");
        // Created by someone else after our check: the exclusive flag decides.
        let raced = client.create_file("/late").await;
        assert!(matches!(raced, Err(ProtoSshError::AlreadyExists)));
        assert_eq!(files.lock().unwrap()["/late"], b"theirs");
    }

    #[tokio::test]
    async fn create_file_reports_permission_and_bad_names() {
        let (client, files) = memory_client().await;
        let denied = client.create_file("/locked/x").await;
        assert!(matches!(denied, Err(ProtoSshError::PermissionDenied)));
        for bad in ["", "/", "/dir/", "/dir/.", "/dir/..", "/dir/a\\b"] {
            let result = client.create_file(bad).await;
            assert!(
                matches!(result, Err(ProtoSshError::InvalidFileName)),
                "{bad:?}"
            );
        }
        assert!(files.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn cancelled_chunk_upload_deletes_only_its_own_file() {
        let (client, files) = memory_client().await;
        files.lock().unwrap().insert("/old".into(), b"old".to_vec());
        let cancel = CancelFlag::default();
        client
            .write_chunk("/new", b"part 1, ", false, &cancel)
            .await
            .unwrap();
        client
            .write_chunk("/new", b"part 2", true, &cancel)
            .await
            .unwrap();
        assert_eq!(files.lock().unwrap()["/new"], b"part 1, part 2");
        cancel.cancel();
        let next = client.write_chunk("/new", b"part 3", true, &cancel).await;
        assert!(matches!(next, Err(ProtoSshError::Cancelled)));
        // Stopped before its first chunk: the file with that name stays.
        let first = client.write_chunk("/old", b"new", false, &cancel).await;
        assert!(matches!(first, Err(ProtoSshError::Cancelled)));
        assert_eq!(files.lock().unwrap().len(), 1);
        assert_eq!(files.lock().unwrap()["/old"], b"old");
    }

    #[tokio::test]
    async fn chunk_upload_can_be_cancelled_while_a_chunk_is_running() {
        let (client, files) = memory_client().await;
        let cancel = CancelFlag::default();
        let stop = cancel.clone();
        let chunk = vec![1u8; 8 * 1024 * 1024];
        let (result, ()) = tokio::join!(
            client.write_chunk("/big.bin", &chunk, false, &cancel),
            async move {
                tokio::time::sleep(Duration::from_millis(20)).await;
                stop.cancel();
            }
        );
        assert!(matches!(result, Err(ProtoSshError::Cancelled)));
        assert!(files.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn cancelled_download_keeps_the_old_local_file() {
        let (client, files) = memory_client().await;
        let content = vec![3u8; 2 * 1024 * 1024];
        files
            .lock()
            .unwrap()
            .insert("/big.bin".into(), content.clone());
        let dir = temp_dir("download");
        let local = dir.join("big.bin");
        std::fs::write(&local, b"old").unwrap();

        let cancel = CancelFlag::default();
        let stop = cancel.clone();
        let result = client
            .download_file("/big.bin", &local, &cancel, |p| {
                if p.transferred >= 256 * 1024 {
                    stop.cancel();
                }
            })
            .await;
        assert!(matches!(result, Err(ProtoSshError::Cancelled)));
        assert_eq!(std::fs::read(&local).unwrap(), b"old");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no .part left");

        let done = client
            .download_file("/big.bin", &local, &CancelFlag::default(), |_| {})
            .await;
        assert_eq!(done.unwrap(), content.len() as u64);
        assert_eq!(std::fs::read(&local).unwrap(), content);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no .part left");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Pass data on at `rate` bytes per second.
    async fn slow_line(
        mut from: impl tokio::io::AsyncRead + Unpin,
        mut to: impl tokio::io::AsyncWrite + Unpin,
        rate: u32,
    ) {
        let mut buf = [0u8; 4096];
        while let Ok(n) = from.read(&mut buf).await {
            if n == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_secs(1) * n as u32 / rate).await;
            if to.write_all(&buf[..n]).await.is_err() {
                break;
            }
        }
    }

    /// The clock is paused, so the slow transfers take no real time.
    #[tokio::test(start_paused = true)]
    async fn transfers_survive_a_slow_line() {
        const RATE: u32 = 25_000;
        let files = Files::default();
        let (ours, near) = tokio::io::duplex(1024 * 1024);
        let (far, theirs) = tokio::io::duplex(4096);
        russh_sftp::server::run(theirs, MemoryServer(files.clone())).await;
        let (near_read, near_write) = tokio::io::split(near);
        let (far_read, far_write) = tokio::io::split(far);
        tokio::spawn(slow_line(near_read, far_write, RATE));
        tokio::spawn(slow_line(far_read, near_write, RATE));
        let client = SftpClient::from_stream(ours).await.unwrap();

        let content = vec![5u8; 2 * 1024 * 1024];
        let sent = client
            .upload_stream(
                "/slow.bin",
                &mut content.as_slice(),
                None,
                &CancelFlag::default(),
                |_| {},
            )
            .await;
        assert_eq!(sent.unwrap(), content.len() as u64);
        assert_eq!(files.lock().unwrap()["/slow.bin"], content);

        let mut received = Vec::new();
        let got = client
            .download_stream("/slow.bin", &mut received, |_| {})
            .await;
        assert_eq!(got.unwrap(), content.len() as u64);
        assert_eq!(received, content);
    }

    fn entry(name: &str, is_dir: bool) -> RemoteEntry {
        RemoteEntry {
            name: name.to_string(),
            path: join_remote_path("/", name),
            is_dir,
            is_symlink: false,
            size: 0,
            modified_unix: None,
            permissions: None,
        }
    }

    #[test]
    fn join_remote_path_handles_edge_cases() {
        assert_eq!(join_remote_path("/", "etc"), "/etc");
        assert_eq!(join_remote_path("/var/log/", "syslog"), "/var/log/syslog");
        assert_eq!(
            join_remote_path("/home/user", ".bashrc"),
            "/home/user/.bashrc"
        );
        assert_eq!(join_remote_path("", "file.txt"), "file.txt");
    }

    #[test]
    fn sort_entries_places_directories_first_case_insensitive() {
        let mut entries = vec![
            entry("zebra.txt", false),
            entry("var", true),
            entry("Alpha.txt", false),
            entry("Etc", true),
        ];
        sort_entries(&mut entries);
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["Etc", "var", "Alpha.txt", "zebra.txt"]);
    }
}
