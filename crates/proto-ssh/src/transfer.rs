//! Transfers of whole files that can wait, keep to a speed and go on after the
//! connection was lost.
//!
//! A transfer that loses its connection fails with a "lost" error and leaves a
//! [`Partial`] behind: what has arrived so far and which version of the source it
//! is from. The next attempt, over a new connection, starts from there. Every
//! other failure deletes what was written.

use std::io::{ErrorKind, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, UNIX_EPOCH};

use russh_sftp::client::error::Error as SftpError;
use russh_sftp::protocol::{FileAttributes, OpenFlags, StatusCode};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::sync::watch;
use tokio::time::Instant;

use crate::error::{ProtoSshError, Result};
use crate::sftp::{open_error, CancelFlag, SftpClient, TransferProgress, TRANSFER_CHUNK_SIZE};

/// An upload goes on this far before the end of what the server has. Blocks are
/// sent without waiting for each answer (at most 512 KB), and a server that went
/// down may not have stored the last ones.
const REWIND: u64 = 4 * 1024 * 1024;
/// Longest wait for a sign of life after an error.
pub(crate) const ALIVE_TIMEOUT: Duration = Duration::from_secs(5);

/// Holds transfers back while the person has paused them. Clones share the state.
#[derive(Debug, Clone)]
pub struct Gate(Arc<watch::Sender<bool>>);

impl Default for Gate {
    fn default() -> Self {
        Self(Arc::new(watch::Sender::new(false)))
    }
}

impl Gate {
    /// Pause or go on.
    pub fn set_paused(&self, paused: bool) {
        self.0.send_replace(paused);
    }

    async fn passed(&self) {
        // Cannot fail: `self` keeps the sender alive.
        let _ = self.0.subscribe().wait_for(|paused| !*paused).await;
    }
}

#[derive(Debug, Default)]
struct Budget {
    /// Bytes per second; 0 = no limit.
    rate: u64,
    /// When everything that was let through so far is paid for.
    free_at: Option<Instant>,
}

/// One speed for all transfers that share it, in both directions together.
#[derive(Debug, Clone, Default)]
pub struct SpeedLimit(Arc<Mutex<Budget>>);

impl SpeedLimit {
    /// Bytes per second; 0 = no limit. Applies to running transfers at once.
    pub fn set(&self, rate: u64) {
        let mut budget = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if budget.rate != rate {
            *budget = Budget {
                rate,
                free_at: None,
            };
        }
    }

    async fn take(&self, bytes: usize) {
        let until = {
            let mut budget = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            if budget.rate == 0 {
                return;
            }
            let now = Instant::now();
            // Time that nobody used is not saved up.
            let start = budget.free_at.map_or(now, |at| at.max(now));
            #[allow(clippy::cast_precision_loss)]
            let cost = Duration::from_secs_f64(bytes as f64 / budget.rate as f64);
            budget.free_at = Some(start + cost);
            start
        };
        tokio::time::sleep_until(until).await;
    }
}

/// What acts on a running transfer from outside.
#[derive(Debug, Clone, Default)]
pub struct TransferControl {
    /// Stops it for good.
    pub cancel: CancelFlag,
    /// Holds it back.
    pub gate: Gate,
    /// Slows it down.
    pub limit: SpeedLimit,
}

impl TransferControl {
    /// Before `bytes` go on.
    pub(crate) async fn pass(&self, bytes: usize) {
        self.gate.passed().await;
        self.limit.take(bytes).await;
    }
}

/// Which version of a file a transfer has read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Version {
    size: Option<u64>,
    modified: Option<u64>,
}

impl Version {
    pub(crate) fn of(meta: &FileAttributes) -> Self {
        Self {
            size: meta.size,
            modified: meta.mtime.map(u64::from),
        }
    }

    fn of_local(meta: &std::fs::Metadata) -> Self {
        let modified = meta.modified().ok();
        Self {
            size: Some(meta.len()),
            modified: modified
                .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
                .map(|age| u64::try_from(age.as_nanos()).unwrap_or(u64::MAX)),
        }
    }

    /// A file whose size or date is not known may have changed.
    fn is_same(self, other: Self) -> bool {
        self.size.is_some() && self.modified.is_some() && self == other
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Place {
    Local(PathBuf),
    Remote(String),
}

/// What is left of a transfer that lost its connection.
#[derive(Debug, Clone)]
pub struct Partial {
    /// `None`: whoever sends it knows itself where to go on.
    source: Option<Version>,
    place: Place,
    /// Bytes given to the connection; not all of them need to have arrived.
    sent: u64,
}

impl Partial {
    pub(crate) fn remote(source: Option<Version>, path: &str, sent: u64) -> Self {
        Self {
            source,
            place: Place::Remote(path.to_owned()),
            sent,
        }
    }

    /// What is left of a file sent with [`SftpClient::write_chunk`].
    pub fn of_chunks(path: &str, sent: u64) -> Self {
        Self::remote(None, path, sent)
    }

    /// Whether it lies on a server, whose connection is needed to delete it.
    pub fn is_remote(&self) -> bool {
        matches!(self.place, Place::Remote(_))
    }

    /// Whether this is what is left of `path`, from this version of the source.
    fn fits(&self, source: Version, path: &str) -> bool {
        self.source.is_some_and(|known| known.is_same(source))
            && matches!(&self.place, Place::Remote(known) if known == path)
    }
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

/// The part of an earlier attempt, open at its end, if it can be gone on with.
async fn reopen_part(partial: Partial, source: Version) -> Option<(PathBuf, tokio::fs::File, u64)> {
    let Place::Local(path) = partial.place else {
        return None;
    };
    let usable = async {
        if !partial.source.is_some_and(|known| known.is_same(source)) {
            return None;
        }
        let file = tokio::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .await
            .ok()?;
        let len = file.metadata().await.ok()?.len();
        // Another length means that someone else wrote to it.
        (len <= partial.sent).then_some((file, len))
    }
    .await;
    if let Some((file, len)) = usable {
        return Some((path, file, len));
    }
    let _ = tokio::fs::remove_file(&path).await;
    None
}

impl SftpClient {
    /// Whether the server still answers; a refusal is an answer too.
    pub(crate) async fn is_alive(&self) -> bool {
        matches!(
            tokio::time::timeout(ALIVE_TIMEOUT, self.session.canonicalize(".")).await,
            Ok(Ok(_) | Err(SftpError::Status(_)))
        )
    }

    /// An error of a file that was open: the connection is gone, or `err`.
    async fn failure(&self, err: std::io::Error) -> ProtoSshError {
        if self.is_alive().await {
            ProtoSshError::Io(err)
        } else {
            ProtoSshError::Disconnected
        }
    }

    /// Where an upload to `path` goes on; 0 = from the start.
    pub(crate) async fn resume_at(
        &self,
        partial: Option<&Partial>,
        source: Version,
        path: &str,
    ) -> Result<u64> {
        let Some(partial) = partial.filter(|partial| partial.fits(source, path)) else {
            return Ok(0);
        };
        match self.session.metadata(path).await {
            Ok(meta) => {
                let there = meta.size.unwrap_or(0);
                // More than was sent: someone else has written to it.
                Ok(if there > partial.sent {
                    0
                } else {
                    there.saturating_sub(REWIND)
                })
            }
            Err(SftpError::Status(status)) if status.status_code == StatusCode::NoSuchFile => Ok(0),
            Err(err) => Err(open_error(err, ProtoSshError::PermissionDenied)),
        }
    }

    /// Open `path` for writing at `offset`; a new start replaces its content.
    pub(crate) async fn open_at(
        &self,
        path: &str,
        offset: u64,
    ) -> std::result::Result<russh_sftp::client::fs::File, SftpError> {
        let flags = if offset == 0 {
            OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::WRITE
        } else {
            OpenFlags::WRITE
        };
        let mut file = self.session.open_with_flags(path, flags).await?;
        // Only sets the position, nothing is sent.
        let _ = file.seek(SeekFrom::Start(offset)).await;
        Ok(file)
    }

    /// An attempt failed before it changed anything: what an earlier one left is
    /// kept for the next one, or deleted if there will be none.
    async fn not_started(
        &self,
        err: ProtoSshError,
        before: Option<Partial>,
        partial: &mut Option<Partial>,
    ) -> ProtoSshError {
        if matches!(err, ProtoSshError::Disconnected | ProtoSshError::Timeout) {
            *partial = before;
            return ProtoSshError::Disconnected;
        }
        if let Some(before) = before {
            self.discard(before).await;
        }
        err
    }

    /// Upload a local file to `remote_path`.
    ///
    /// `partial` holds what an earlier attempt left and gets what this one leaves.
    /// Cancelling and every failure but a lost connection delete the partly
    /// written file.
    pub async fn upload_file<F>(
        &self,
        local_path: &Path,
        remote_path: &str,
        control: &TransferControl,
        partial: &mut Option<Partial>,
        mut on_progress: F,
    ) -> Result<u64>
    where
        F: FnMut(TransferProgress),
    {
        let before = partial.take();
        let opened = control
            .cancel
            .guard(async {
                let mut file = tokio::fs::File::open(local_path).await?;
                let source = Version::of_local(&file.metadata().await?);
                let offset = self.resume_at(before.as_ref(), source, remote_path).await?;
                file.seek(SeekFrom::Start(offset)).await?;
                let remote = self
                    .open_at(remote_path, offset)
                    .await
                    .map_err(|err| open_error(err, ProtoSshError::PermissionDenied))?;
                Ok((offset, remote, file, source))
            })
            .await;
        let (offset, mut remote, mut file, source) = match opened {
            Ok(opened) => opened,
            Err(err) => return Err(self.not_started(err, before, partial).await),
        };

        let total = source.size;
        let mut transferred = offset;
        let copied = control
            .cancel
            .guard(async {
                on_progress(TransferProgress { transferred, total });
                let mut buf = vec![0u8; TRANSFER_CHUNK_SIZE];
                loop {
                    let n = file.read(&mut buf).await?;
                    if n == 0 {
                        break;
                    }
                    control.pass(n).await;
                    if let Err(err) = remote.write_all(&buf[..n]).await {
                        return Err(self.failure(err).await);
                    }
                    transferred = transferred.saturating_add(n as u64);
                    on_progress(TransferProgress { transferred, total });
                }
                // Waits for the server to confirm every block.
                if let Err(err) = remote.flush().await {
                    return Err(self.failure(err).await);
                }
                Ok(())
            })
            .await;
        match copied {
            Ok(()) => {
                let _ = remote.shutdown().await;
                Ok(transferred)
            }
            Err(ProtoSshError::Disconnected) => {
                *partial = Some(Partial::remote(Some(source), remote_path, transferred));
                Err(ProtoSshError::Disconnected)
            }
            Err(err) => {
                self.discard_upload(remote_path, Some(remote)).await;
                Err(err)
            }
        }
    }

    /// Download `remote_path` to a local file.
    ///
    /// The data goes to a `.part` file next to `local_path` first, so a stopped
    /// or failed download leaves neither a broken file nor a lost old one.
    /// `partial` holds what an earlier attempt left and gets what this one leaves.
    pub async fn download_file<F>(
        &self,
        remote_path: &str,
        local_path: &Path,
        control: &TransferControl,
        partial: &mut Option<Partial>,
        mut on_progress: F,
    ) -> Result<u64>
    where
        F: FnMut(TransferProgress),
    {
        let before = partial.take();
        let opened = control
            .cancel
            .guard(async {
                let denied = || ProtoSshError::FileReadDenied;
                let remote = self
                    .session
                    .open(remote_path)
                    .await
                    .map_err(|err| open_error(err, denied()))?;
                // Of the open file. Some servers do not tell.
                let meta = match remote.metadata().await {
                    Err(err) if !matches!(err, SftpError::Status(_)) => {
                        return Err(open_error(err, denied()))
                    }
                    meta => meta.ok(),
                };
                Ok((remote, meta))
            })
            .await;
        let (mut remote, meta) = match opened {
            Ok(opened) => opened,
            Err(err) => return Err(self.not_started(err, before, partial).await),
        };
        let total = meta.as_ref().and_then(|meta| meta.size);
        let source = meta.as_ref().map(Version::of);

        let resumed = match (before, source) {
            (Some(before), Some(source)) => reopen_part(before, source).await,
            (Some(before), None) => {
                self.discard(before).await;
                None
            }
            (None, _) => None,
        };
        let (part, mut file, offset) = match resumed {
            Some(resumed) => resumed,
            None => {
                let (part, file) = create_part(local_path).await?;
                (part, file, 0)
            }
        };

        let mut transferred = offset;
        let copied = control
            .cancel
            .guard(async {
                // Only sets the position, nothing is sent.
                remote.seek(SeekFrom::Start(offset)).await?;
                on_progress(TransferProgress { transferred, total });
                let mut buf = vec![0u8; TRANSFER_CHUNK_SIZE];
                loop {
                    let n = match remote.read(&mut buf).await {
                        Ok(n) => n,
                        Err(err) => return Err(self.failure(err).await),
                    };
                    if n == 0 {
                        break;
                    }
                    control.pass(n).await;
                    file.write_all(&buf[..n]).await?;
                    transferred = transferred.saturating_add(n as u64);
                    on_progress(TransferProgress { transferred, total });
                }
                file.flush().await?;
                // An early end must come from the file, not from the connection.
                if total.is_some_and(|total| transferred < total) && !self.is_alive().await {
                    return Err(ProtoSshError::Disconnected);
                }
                Ok(())
            })
            .await;
        // Waits for writes still running on the blocking pool, then closes the file.
        drop(file.into_std().await);
        let result = match copied {
            Ok(()) => {
                let _ = remote.shutdown().await;
                tokio::fs::rename(&part, local_path)
                    .await
                    .map_err(ProtoSshError::from)
            }
            Err(ProtoSshError::Disconnected) if source.is_some() => {
                *partial = Some(Partial {
                    source,
                    place: Place::Local(part),
                    sent: transferred,
                });
                return Err(ProtoSshError::Disconnected);
            }
            failed => failed,
        };
        if result.is_err() {
            let _ = tokio::fs::remove_file(&part).await;
        }
        result.map(|()| transferred)
    }

    /// Read a file to its end, block by block, without storing it.
    pub async fn read_all(
        &self,
        path: &str,
        control: &TransferControl,
        mut on_data: impl FnMut(&[u8]),
    ) -> Result<()> {
        let reading = async {
            let opened = self.session.open(path).await;
            let mut file = opened.map_err(|err| open_error(err, ProtoSshError::FileReadDenied))?;
            let mut buf = vec![0u8; TRANSFER_CHUNK_SIZE];
            loop {
                match file.read(&mut buf).await {
                    Ok(0) => return Ok(()),
                    Ok(n) => {
                        control.pass(n).await;
                        on_data(&buf[..n]);
                    }
                    Err(err) => return Err(self.failure(err).await),
                }
            }
        };
        control.cancel.guard(reading).await
    }

    /// Write one chunk of a file being uploaded piecewise (from a browser `File`)
    /// at `offset`. The first chunk creates or empties the file. A chunk may be
    /// sent again after a lost connection.
    ///
    /// Fails with `PartChanged` when the file does not end where it should: then it
    /// has to be sent from the start.
    pub async fn write_chunk(
        &self,
        remote_path: &str,
        data: &[u8],
        offset: u64,
        control: &TransferControl,
    ) -> Result<()> {
        if control.cancel.is_cancelled() {
            // Before the first chunk nothing was uploaded: a file there is not ours.
            if offset > 0 {
                self.discard_upload(remote_path, None).await;
            }
            return Err(ProtoSshError::Cancelled);
        }
        let mut remote = match self.open_at(remote_path, offset).await {
            Ok(remote) => remote,
            Err(err) => {
                return Err(match open_error(err, ProtoSshError::PermissionDenied) {
                    ProtoSshError::Timeout => ProtoSshError::Disconnected,
                    // Deleted since the last chunk.
                    ProtoSshError::FileMissing if offset > 0 => ProtoSshError::PartChanged,
                    err => err,
                });
            }
        };
        let written = control
            .cancel
            .guard(async {
                if offset > 0 {
                    let there = match remote.metadata().await {
                        Ok(meta) => meta.size.unwrap_or(offset),
                        Err(err) => return Err(open_error(err, ProtoSshError::PermissionDenied)),
                    };
                    if there < offset || there > offset + data.len() as u64 {
                        return Err(ProtoSshError::PartChanged);
                    }
                }
                for block in data.chunks(TRANSFER_CHUNK_SIZE) {
                    control.pass(block.len()).await;
                    if let Err(err) = remote.write_all(block).await {
                        return Err(self.failure(err).await);
                    }
                }
                if let Err(err) = remote.flush().await {
                    return Err(self.failure(err).await);
                }
                Ok(())
            })
            .await;
        match written {
            Ok(()) => {
                let _ = remote.shutdown().await;
                Ok(())
            }
            Err(ProtoSshError::Timeout) => Err(ProtoSshError::Disconnected),
            Err(err @ (ProtoSshError::Disconnected | ProtoSshError::PartChanged)) => Err(err),
            Err(err) => {
                self.discard_upload(remote_path, Some(remote)).await;
                Err(err)
            }
        }
    }

    /// Delete what a transfer left, unless someone else has written to it since.
    /// Best effort; a file on a server is deleted only by the client of that server.
    pub async fn discard(&self, partial: Partial) {
        if let Place::Remote(path) = &partial.place {
            let there = self.session.metadata(path.as_str()).await;
            if there.is_ok_and(|meta| meta.size.unwrap_or(0) <= partial.sent) {
                self.discard_upload(path, None).await;
            }
        } else {
            discard_local(partial).await;
        }
    }
}

/// Delete what a download left on this computer.
pub async fn discard_local(partial: Partial) {
    if let Place::Local(path) = partial.place {
        if let Err(err) = tokio::fs::remove_file(&path).await {
            tracing::warn!("sftp: partial download was not deleted: {err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::time::Instant;

    use super::{Partial, SpeedLimit, TransferControl, REWIND};
    use crate::error::ProtoSshError;
    use crate::sftp::tests::{breaking_client, memory_client, put, temp_dir, Files};

    const MB: usize = 1024 * 1024;

    fn data(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i / 7 % 251) as u8).collect()
    }

    fn get(files: &Files, name: &str) -> Vec<u8> {
        files.lock().unwrap()[name].clone()
    }

    #[tokio::test]
    async fn an_upload_goes_on_after_a_lost_connection() {
        let dir = temp_dir("resume-up");
        let (local, content) = (dir.join("a.iso"), data(9 * MB));
        std::fs::write(&local, &content).unwrap();
        let control = TransferControl::default();
        let mut partial = None;

        let (client, files) = breaking_client(7 * MB).await;
        let lost = client
            .upload_file(&local, "/a.iso", &control, &mut partial, |_| {})
            .await;
        assert!(matches!(lost, Err(ProtoSshError::Disconnected)), "{lost:?}");
        assert!(partial.as_ref().is_some_and(Partial::is_remote));

        // Still no connection: nothing is lost.
        let lost = client
            .upload_file(&local, "/a.iso", &control, &mut partial, |_| {})
            .await;
        assert!(matches!(lost, Err(ProtoSshError::Disconnected)));

        let (client, again) = memory_client().await;
        put(&again, "/a.iso", &get(&files, "/a.iso"));
        let arrived = get(&again, "/a.iso").len();
        assert!(arrived > 5 * MB && arrived < content.len(), "{arrived}");
        let mut first = None;
        let sent = client
            .upload_file(&local, "/a.iso", &control, &mut partial, |p| {
                first.get_or_insert(p.transferred);
            })
            .await;
        assert_eq!(sent.unwrap(), content.len() as u64);
        assert_eq!(first, Some(arrived as u64 - REWIND));
        assert!(partial.is_none());
        assert!(get(&again, "/a.iso") == content);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn an_upload_starts_again_when_either_file_has_changed() {
        let dir = temp_dir("resume-changed");
        let (local, content) = (dir.join("a"), data(8 * MB));
        std::fs::write(&local, &content).unwrap();
        let control = TransferControl::default();
        let (client, files) = breaking_client(6 * MB).await;
        let mut partial = None;
        let lost = client
            .upload_file(&local, "/a", &control, &mut partial, |_| {})
            .await;
        assert!(lost.is_err());
        let part = get(&files, "/a");

        let new = vec![9u8; 7 * MB];
        for (local_now, remote_now) in [(&content, vec![1; 8 * MB]), (&new, part)] {
            if *local_now != content {
                std::fs::write(&local, local_now).unwrap();
            }
            let (client, files) = memory_client().await;
            put(&files, "/a", &remote_now);
            let mut first = None;
            client
                .upload_file(&local, "/a", &control, &mut partial.clone(), |p| {
                    first.get_or_insert(p.transferred);
                })
                .await
                .unwrap();
            assert_eq!(first, Some(0));
            assert!(get(&files, "/a") == *local_now);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn a_download_goes_on_after_a_lost_connection() {
        let dir = temp_dir("resume-down");
        let (local, content) = (dir.join("a.iso"), data(9 * MB));
        std::fs::write(&local, b"old").unwrap();
        let control = TransferControl::default();
        let mut partial = None;
        let (client, files) = breaking_client(6 * MB).await;
        put(&files, "/a.iso", &content);
        let lost = client
            .download_file("/a.iso", &local, &control, &mut partial, |_| {})
            .await;
        assert!(matches!(lost, Err(ProtoSshError::Disconnected)), "{lost:?}");
        // The old file is untouched until the new one is complete.
        assert_eq!(std::fs::read(&local).unwrap(), b"old");
        let arrived = std::fs::metadata(dir.join("a.iso.part")).unwrap().len();
        assert!(arrived > 4 * MB as u64, "{arrived}");

        let (client, files) = memory_client().await;
        put(&files, "/a.iso", &content);
        let mut kept = partial.clone();
        let mut first = None;
        let got = client
            .download_file("/a.iso", &local, &control, &mut partial, |p| {
                first.get_or_insert(p.transferred);
            })
            .await;
        assert_eq!(got.unwrap(), content.len() as u64);
        assert_eq!(first, Some(arrived));
        assert!(std::fs::read(&local).unwrap() == content);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no .part left");

        // Another file by now, and a part that is not there any more.
        put(&files, "/a.iso", &data(MB));
        client
            .download_file("/a.iso", &local, &control, &mut kept, |_| {})
            .await
            .unwrap();
        assert!(std::fs::read(&local).unwrap() == data(MB));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn a_copy_goes_on_whichever_side_was_lost() {
        let content = data(9 * MB);
        for source_breaks in [true, false] {
            let control = TransferControl::default();
            let mut partial = None;
            let (from, source) = if source_breaks {
                breaking_client(6 * MB).await
            } else {
                memory_client().await
            };
            let (to, target) = if source_breaks {
                memory_client().await
            } else {
                breaking_client(6 * MB).await
            };
            put(&source, "/a", &content);
            let lost = from
                .copy_file("/a", &to, "/b", &control, &mut partial, |_| {})
                .await;
            assert!(
                matches!(
                    (&lost, source_breaks),
                    (Err(ProtoSshError::CopySourceLost), true)
                        | (Err(ProtoSshError::CopyTargetLost), false)
                ),
                "{lost:?}"
            );
            let (from, source) = memory_client().await;
            let (to, again) = memory_client().await;
            put(&source, "/a", &content);
            put(&again, "/b", &get(&target, "/b"));
            let arrived = get(&again, "/b").len();
            let mut least = u64::MAX;
            from.copy_file("/a", &to, "/b", &control, &mut partial, |p| {
                least = least.min(p.transferred);
            })
            .await
            .unwrap();
            assert!(least >= arrived as u64 - REWIND && least > 0);
            assert!(get(&again, "/b") == content);
        }
    }

    #[tokio::test]
    async fn chunks_can_be_sent_again_but_never_leave_a_gap() {
        let (client, files) = memory_client().await;
        let control = TransferControl::default();
        for (part, offset) in [(b"part 1, ", 0), (b"part 2, ", 8), (b"part 2, ", 8)] {
            client
                .write_chunk("/a", part, offset, &control)
                .await
                .unwrap();
        }
        assert_eq!(get(&files, "/a"), b"part 1, part 2, ");
        for (path, offset) in [("/a", 20), ("/a", 4), ("/gone", 4)] {
            let bad = client.write_chunk(path, b"x", offset, &control).await;
            assert!(matches!(bad, Err(ProtoSshError::PartChanged)));
        }
        assert_eq!(get(&files, "/a"), b"part 1, part 2, ");
    }

    #[tokio::test]
    async fn what_someone_else_has_written_is_not_deleted() {
        let (client, files) = memory_client().await;
        put(&files, "/mine", b"half");
        put(&files, "/theirs", b"much longer");
        for name in ["/mine", "/theirs"] {
            client.discard(Partial::of_chunks(name, 4)).await;
        }
        assert_eq!(files.lock().unwrap().len(), 1);
        assert_eq!(get(&files, "/theirs"), b"much longer");
    }

    #[tokio::test]
    async fn a_paused_transfer_waits_and_can_still_be_cancelled() {
        let dir = temp_dir("pause");
        let local = dir.join("a");
        std::fs::write(&local, data(MB)).unwrap();
        let (client, files) = memory_client().await;
        let control = TransferControl::default();
        control.gate.set_paused(true);
        let wait = Duration::from_millis(100);
        let mut partial = None;
        {
            let upload = client.upload_file(&local, "/a", &control, &mut partial, |_| {});
            tokio::pin!(upload);
            assert!(tokio::time::timeout(wait, &mut upload).await.is_err());
            assert_eq!(get(&files, "/a").len(), 0);
            control.gate.set_paused(false);
            assert_eq!(upload.await.unwrap(), MB as u64);
        }
        control.gate.set_paused(true);
        let stop = control.cancel.clone();
        let (stopped, ()) = tokio::join!(
            client.upload_file(&local, "/a", &control, &mut partial, |_| {}),
            async move {
                tokio::time::sleep(wait).await;
                stop.cancel();
            }
        );
        assert!(matches!(stopped, Err(ProtoSshError::Cancelled)));
        assert!(files.lock().unwrap().is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn the_speed_limit_is_shared_and_can_change() {
        let limit = SpeedLimit::default();
        let start = Instant::now();
        limit.take(1000 * MB).await;
        assert_eq!(start.elapsed(), Duration::ZERO);
        limit.set(1000);
        let other = limit.clone();
        tokio::join!(
            async {
                for _ in 0..5 {
                    limit.take(1000).await;
                }
            },
            async {
                for _ in 0..5 {
                    other.take(1000).await;
                }
            }
        );
        // The last of ten seconds is not waited for.
        assert_eq!(start.elapsed().as_secs(), 9);
        limit.set(0);
        let start = Instant::now();
        limit.take(MB).await;
        assert_eq!(start.elapsed(), Duration::ZERO);
    }
}
