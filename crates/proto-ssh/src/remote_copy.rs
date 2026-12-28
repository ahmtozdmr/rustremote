//! Copying a file from one server to another without storing it on this computer.

use std::io;

use russh_sftp::client::error::Error as SftpError;
use russh_sftp::protocol::{FileAttributes, StatusCode};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use uuid::Uuid;

use crate::error::{ProtoSshError, Result};
use crate::sftp::{
    check_regular, join_remote_path, open_error, SftpClient, TransferProgress, TRANSFER_CHUNK_SIZE,
};
use crate::transfer::{Partial, TransferControl, Version, ALIVE_TIMEOUT};

/// Read, write and execute for owner, group and others. The bits that lend the
/// rights of the owner (setuid) are not carried to another server.
const RWX_BITS: u32 = 0o777;

/// A lost connection names the server it was lost to.
fn lost(err: ProtoSshError, side: ProtoSshError) -> ProtoSshError {
    match err {
        ProtoSshError::Disconnected | ProtoSshError::Timeout => side,
        other => other,
    }
}

/// Folder and name of an absolute path.
fn split_path(path: &str) -> (&str, &str) {
    match path.rsplit_once('/') {
        Some(("", name)) => ("/", name),
        Some(parts) => parts,
        None => ("", path),
    }
}

impl SftpClient {
    /// Copy the file `source` of this server to `path` on `target`.
    ///
    /// An existing file is replaced in place and keeps its owner and mode; a new
    /// one gets the permissions of the source. A copy that does not get to its
    /// end is deleted, unless a connection was lost: then `partial` tells the next
    /// attempt where to go on. A file is never copied onto itself, which would
    /// empty it.
    pub async fn copy_file<F>(
        &self,
        source: &str,
        target: &SftpClient,
        path: &str,
        control: &TransferControl,
        partial: &mut Option<Partial>,
        mut on_progress: F,
    ) -> Result<u64>
    where
        F: FnMut(TransferProgress),
    {
        let read_error = |err| {
            lost(
                open_error(err, ProtoSshError::FileReadDenied),
                ProtoSshError::CopySourceLost,
            )
        };
        let write_error = |err| {
            lost(
                open_error(err, ProtoSshError::CopyDenied),
                ProtoSshError::CopyTargetLost,
            )
        };

        let cancel = &control.cancel;
        let before = partial.take();
        let opened = cancel
            .guard(async {
                let meta = self.session.metadata(source).await.map_err(read_error)?;
                check_regular(&meta)?;
                // Before the target is touched: an unreadable file must not empty it.
                let reader = self.session.open(source).await.map_err(read_error)?;
                let existing = match target.session.metadata(path).await {
                    Ok(existing) => Some(existing),
                    Err(SftpError::Status(status))
                        if status.status_code == StatusCode::NoSuchFile =>
                    {
                        None
                    }
                    Err(err) => return Err(write_error(err)),
                };
                let offset = target
                    .resume_at(before.as_ref(), Version::of(&meta), path)
                    .await
                    .map_err(|err| lost(err, ProtoSshError::CopyTargetLost))?;
                Ok((meta, reader, existing, offset))
            })
            .await;
        let (meta, mut reader, existing, offset) = match opened {
            Ok(opened) => opened,
            Err(err) => {
                match (&err, before) {
                    // Nothing was changed: what an earlier attempt left is still there.
                    (ProtoSshError::CopySourceLost | ProtoSshError::CopyTargetLost, before) => {
                        *partial = before;
                    }
                    (_, Some(before)) => target.discard(before).await,
                    _ => {}
                }
                return Err(err);
            }
        };
        if let Some(existing) = &existing {
            check_regular(existing)?;
            // The part of an earlier attempt has been through this.
            if offset == 0
                && self
                    .is_same_file(source, &meta, target, path, existing)
                    .await?
            {
                return Err(ProtoSshError::CopySameFile);
            }
        }
        if cancel.is_cancelled() {
            return Err(ProtoSshError::Cancelled);
        }

        let mut writer = target.open_at(path, offset).await.map_err(write_error)?;
        let mut transferred = offset;
        let copied = cancel
            .guard(async {
                if let (None, Some(mode)) = (&existing, meta.permissions) {
                    // Before the content: a private key must not be readable for
                    // others, not even for a moment. Not every server has modes.
                    let mut attrs = FileAttributes::empty();
                    attrs.permissions = Some(mode & RWX_BITS);
                    let _ = target.session.set_metadata(path, attrs).await;
                }
                // Only sets the position, nothing is sent.
                reader.seek(io::SeekFrom::Start(offset)).await?;
                let mut buf = vec![0u8; TRANSFER_CHUNK_SIZE];
                loop {
                    let n = match reader.read(&mut buf).await {
                        Ok(n) => n,
                        Err(err) => return Err(self.read_failure(&err).await),
                    };
                    if n == 0 {
                        break;
                    }
                    control.pass(n).await;
                    if let Err(err) = writer.write_all(&buf[..n]).await {
                        return Err(target.write_failure(&err).await);
                    }
                    transferred = transferred.saturating_add(n as u64);
                    on_progress(TransferProgress {
                        transferred,
                        total: meta.size,
                    });
                }
                // An early end must come from the file, not from the connection.
                if meta.size.is_some_and(|size| transferred < size) && !self.is_alive().await {
                    return Err(ProtoSshError::CopySourceLost);
                }
                Ok(())
            })
            .await;
        // The close confirms every block that is still on its way.
        let err = match copied {
            Ok(()) => match writer.shutdown().await {
                Ok(()) => return Ok(transferred),
                Err(err) => target.write_failure(&err).await,
            },
            Err(err) => err,
        };
        if matches!(
            err,
            ProtoSshError::CopySourceLost | ProtoSshError::CopyTargetLost
        ) {
            // Closed, so that a server that still answers has stored everything.
            let _ = tokio::time::timeout(ALIVE_TIMEOUT, writer.shutdown()).await;
            *partial = Some(Partial::remote(Some(Version::of(&meta)), path, transferred));
        } else {
            target.discard_upload(path, Some(writer)).await;
        }
        Err(err)
    }

    async fn read_failure(&self, err: &io::Error) -> ProtoSshError {
        if self.is_alive().await {
            ProtoSshError::CopyRead(err.to_string())
        } else {
            ProtoSshError::CopySourceLost
        }
    }

    async fn write_failure(&self, err: &io::Error) -> ProtoSshError {
        if self.is_alive().await {
            ProtoSshError::CopyWrite(err.to_string())
        } else {
            ProtoSshError::CopyTargetLost
        }
    }

    /// Whether both paths lead to one file: two sessions may be on the same
    /// server or on servers that share a disk.
    ///
    /// Neither names nor host keys can tell (cloned machines have the same
    /// ones), so a short-lived empty file is made beside the target and looked
    /// for beside the source.
    async fn is_same_file(
        &self,
        source: &str,
        meta: &FileAttributes,
        target: &SftpClient,
        path: &str,
        existing: &FileAttributes,
    ) -> Result<bool> {
        let owner = |attrs: &FileAttributes| (attrs.uid, attrs.gid, attrs.permissions);
        if owner(meta) != owner(existing) {
            return Ok(false);
        }
        // The best guess where the folder cannot be written to.
        let alike = meta.size == existing.size && meta.mtime == existing.mtime;
        // Links are resolved, on servers that can do it.
        let real = |found: Result<String>, given: &str| found.unwrap_or_else(|_| given.to_string());
        let source = real(self.canonicalize(source).await, source);
        let path = real(target.canonicalize(path).await, path);
        let ((source_dir, source_name), (dir, name)) = (split_path(&source), split_path(&path));
        if source_name != name {
            return Ok(alike);
        }
        let probe = format!(".rustremote-{}", Uuid::new_v4());
        let beside_target = join_remote_path(dir, &probe);
        if target.create_file(&beside_target).await.is_err() {
            return Ok(alike);
        }
        let seen = self
            .entry_exists(&join_remote_path(source_dir, &probe))
            .await;
        if let Err(err) = target.remove_file(&beside_target).await {
            tracing::warn!("sftp: probe file was not deleted: {err}");
        }
        Ok(seen)
    }
}
