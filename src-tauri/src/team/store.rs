//! The places a team list can be kept in: a folder or an SFTP server.

use std::future::Future;
use std::io::{ErrorKind, Read as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use rustremote_proto_ssh::sftp::join_remote_path;
use rustremote_proto_ssh::{
    CancelFlag, HostKeyPolicy, ProtoSshError, SftpClient, SshConnectConfig, SshCredentials,
    SshSession,
};
use rustremote_team::record::MAX_FILE;
use rustremote_team::sync::Location;
use rustremote_team::{Place, Store, StoreEntry, StoreError};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::auto_backup::write_atomic;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// For one file or folder listing on the server.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(60);
/// A server that is gone is noticed this way.
const KEEPALIVE: Duration = Duration::from_secs(30);

/// Login of this person at the SFTP server of a list. Kept in the vault.
#[derive(Clone, Default, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
#[serde(rename_all = "camelCase")]
pub struct SftpLogin {
    /// Account on the server.
    pub username: String,
    /// Password, or passphrase of the key file.
    #[serde(default)]
    pub password: String,
    /// Key file instead of a password.
    #[serde(default)]
    pub key_path: Option<String>,
    /// The app setting about outdated SSH algorithms, not a part of the login:
    /// set where one comes from, see `sftp_login` and `place`.
    #[serde(skip)]
    pub modern_only: bool,
}

const REQUESTS: &str = "istekler";

/// Name of the folder a person puts requests into: their account at the
/// server, which the server can protect, or the code of their key.
pub fn request_folder(login: Option<&SftpLogin>, code: &str) -> String {
    let name = login.map_or(code, |login| login.username.trim());
    let safe = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '@' | '.');
    let name: String = name
        .chars()
        .map(|c| if safe(c) { c } else { '_' })
        .collect();
    // Never the folder itself or the one above.
    if name.chars().all(|c| c == '.') {
        return code.to_owned();
    }
    name
}

/// Folder of a place below the folder of the list.
fn folder_of(place: &Place) -> String {
    match place {
        Place::List => "liste".into(),
        Place::Requests => REQUESTS.into(),
        Place::From(name) => format!("{REQUESTS}/{name}"),
    }
}

/// An open store.
pub enum AnyStore {
    /// Folder on this computer or in the network.
    Folder(FolderStore),
    /// Connected SFTP server.
    Sftp(SftpStore),
}

impl AnyStore {
    /// Connect to `location`.
    pub async fn open(location: &Location, login: Option<SftpLogin>) -> Result<Self, StoreError> {
        match location {
            Location::Folder { path } => Ok(Self::Folder(FolderStore(PathBuf::from(path)))),
            Location::Sftp {
                host,
                port,
                path,
                fingerprint,
            } => {
                let login = login.unwrap_or_default();
                let policy = HostKeyPolicy::PinnedSha256(fingerprint.clone());
                let store = SftpStore::connect(host, *port, path, policy, &login).await;
                store.map(Self::Sftp).map_err(refused)
            }
        }
    }

    /// Create the folder of `place` if it is missing.
    pub async fn prepare(&self, place: &Place) -> Result<(), StoreError> {
        match self {
            Self::Folder(store) => store.prepare(place).await,
            Self::Sftp(store) => store.prepare(place).await,
        }
    }

    /// End the connection.
    pub async fn close(self) {
        if let Self::Sftp(store) = self {
            let _ = store.sftp.close().await;
            let _ = store.session.disconnect().await;
        }
    }
}

impl Store for AnyStore {
    async fn list(&self, place: &Place) -> Result<Vec<StoreEntry>, StoreError> {
        match self {
            Self::Folder(store) => store.list(place).await,
            Self::Sftp(store) => store.list(place).await,
        }
    }

    async fn read(&self, place: &Place, name: &str) -> Result<Vec<u8>, StoreError> {
        match self {
            Self::Folder(store) => store.read(place, name).await,
            Self::Sftp(store) => store.read(place, name).await,
        }
    }

    async fn add(&self, place: &Place, name: &str, bytes: &[u8]) -> Result<(), StoreError> {
        match self {
            Self::Folder(store) => store.add(place, name, bytes).await,
            Self::Sftp(store) => store.add(place, name, bytes).await,
        }
    }
}

/// A folder. Every call works on a thread of its own: a network drive that is
/// away blocks for a long time.
pub struct FolderStore(pub PathBuf);

fn io_error(path: &Path, err: &std::io::Error) -> StoreError {
    match err.kind() {
        ErrorKind::NotFound => StoreError::NotFound(path.display().to_string()),
        ErrorKind::PermissionDenied => StoreError::Denied(path.display().to_string()),
        _ => StoreError::Unreachable(format!("{}: {err}", path.display())),
    }
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, StoreError> + Send + 'static,
) -> Result<T, StoreError> {
    match tokio::time::timeout(ANSWER_TIMEOUT, tokio::task::spawn_blocking(work)).await {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => Err(StoreError::Unreachable("background task failed".into())),
        Err(_) => Err(StoreError::Unreachable("no answer in time".into())),
    }
}

impl FolderStore {
    fn path(&self, place: &Place) -> PathBuf {
        self.0.join(folder_of(place))
    }

    async fn prepare(&self, place: &Place) -> Result<(), StoreError> {
        let dir = self.path(place);
        blocking(move || std::fs::create_dir_all(&dir).map_err(|e| io_error(&dir, &e))).await
    }
}

impl Store for FolderStore {
    async fn list(&self, place: &Place) -> Result<Vec<StoreEntry>, StoreError> {
        let dir = self.path(place);
        blocking(move || {
            let mut out = Vec::new();
            for entry in std::fs::read_dir(&dir).map_err(|e| io_error(&dir, &e))? {
                let entry = entry.map_err(|e| io_error(&dir, &e))?;
                // Names that are no text are not ours.
                let Ok(name) = entry.file_name().into_string() else {
                    continue;
                };
                let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
                out.push(StoreEntry { name, is_dir });
            }
            Ok(out)
        })
        .await
    }

    async fn read(&self, place: &Place, name: &str) -> Result<Vec<u8>, StoreError> {
        let path = self.path(place).join(name);
        blocking(move || {
            let file = std::fs::File::open(&path).map_err(|e| io_error(&path, &e))?;
            let mut bytes = Vec::new();
            file.take(MAX_FILE as u64 + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| io_error(&path, &e))?;
            Ok(bytes)
        })
        .await
    }

    async fn add(&self, place: &Place, name: &str, bytes: &[u8]) -> Result<(), StoreError> {
        let (dir, name, bytes) = (self.path(place), name.to_owned(), bytes.to_vec());
        blocking(move || {
            // The name contains the hash of the content: a file of this name is this file.
            if dir.join(&name).exists() {
                return Ok(());
            }
            if !dir.is_dir() {
                return Err(StoreError::NotFound(dir.display().to_string()));
            }
            write_atomic(&dir, &name, &bytes)
                .map(|_| ())
                .map_err(|e| io_error(&dir, &e))
        })
        .await
    }
}

/// A folder on an SFTP server.
pub struct SftpStore {
    session: SshSession,
    sftp: SftpClient,
    root: String,
}

fn refused(err: ProtoSshError) -> StoreError {
    match err {
        ProtoSshError::PermissionDenied
        | ProtoSshError::FileReadDenied
        | ProtoSshError::FileWriteDenied => StoreError::Denied("SFTP".into()),
        ProtoSshError::HostKeyRejected { .. } => StoreError::OtherKey,
        ProtoSshError::AuthFailed(_) => StoreError::Login,
        ProtoSshError::FileMissing => StoreError::NotFound("SFTP".into()),
        // Not every call of the client tells the reason apart; these are the
        // texts of the status codes, not of the server.
        ProtoSshError::Sftp(text) if text.starts_with("Permission denied") => {
            StoreError::Denied("SFTP".into())
        }
        ProtoSshError::Sftp(text) if text.starts_with("No such file") => {
            StoreError::NotFound("SFTP".into())
        }
        other => StoreError::Unreachable(other.to_string()),
    }
}

async fn in_time<T>(work: impl Future<Output = Result<T, ProtoSshError>>) -> Result<T, StoreError> {
    match tokio::time::timeout(ANSWER_TIMEOUT, work).await {
        Ok(result) => result.map_err(refused),
        Err(_) => Err(StoreError::Unreachable(ProtoSshError::Timeout.to_string())),
    }
}

/// Stops a download that is larger than any file of a list.
struct Limited(Vec<u8>);

impl tokio::io::AsyncWrite for Limited {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        if self.0.len() + buf.len() > MAX_FILE {
            return std::task::Poll::Ready(Err(std::io::Error::other("file too large")));
        }
        self.0.extend_from_slice(buf);
        std::task::Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }

    fn poll_shutdown(
        self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }
}

impl SftpStore {
    /// Log in at the server. With an empty pinned fingerprint this fails with
    /// the key of the server before any password is sent.
    pub async fn connect(
        host: &str,
        port: u16,
        root: &str,
        host_key_policy: HostKeyPolicy,
        login: &SftpLogin,
    ) -> Result<Self, ProtoSshError> {
        let password = Zeroizing::new(login.password.clone());
        let credentials = match &login.key_path {
            Some(path) => SshCredentials::PrivateKeyFile {
                path: PathBuf::from(path),
                passphrase: Some(password).filter(|p| !p.is_empty()),
            },
            None => SshCredentials::Password(password),
        };
        let connect = SshSession::connect(SshConnectConfig {
            host: host.to_owned(),
            port,
            username: login.username.clone(),
            credentials,
            host_key_policy,
            connect_timeout: CONNECT_TIMEOUT,
            keepalive_interval: Some(KEEPALIVE),
            modern_only: login.modern_only,
        });
        // Shorter than a login may take elsewhere: everything else that is to be
        // done with team lists waits for this one.
        let session = tokio::time::timeout(ANSWER_TIMEOUT, connect)
            .await
            .map_err(|_| ProtoSshError::Timeout)??;
        let sftp = tokio::time::timeout(ANSWER_TIMEOUT, session.open_sftp())
            .await
            .map_err(|_| ProtoSshError::Timeout)??;
        Ok(Self {
            session,
            sftp,
            root: root.trim_end_matches('/').to_owned(),
        })
    }

    fn path(&self, place: &Place) -> String {
        let root = if self.root.is_empty() {
            "/"
        } else {
            &self.root
        };
        join_remote_path(root, &folder_of(place))
    }

    async fn prepare(&self, place: &Place) -> Result<(), StoreError> {
        if !self.root.is_empty() {
            in_time(self.sftp.ensure_dir(&self.root)).await?;
        }
        if matches!(place, Place::From(_)) {
            in_time(self.sftp.ensure_dir(&self.path(&Place::Requests))).await?;
        }
        in_time(self.sftp.ensure_dir(&self.path(place))).await?;
        Ok(())
    }
}

impl Store for SftpStore {
    async fn list(&self, place: &Place) -> Result<Vec<StoreEntry>, StoreError> {
        let entries = in_time(self.sftp.list_dir(&self.path(place))).await?;
        Ok(entries
            .into_iter()
            .map(|entry| StoreEntry {
                name: entry.name,
                is_dir: entry.is_dir,
            })
            .collect())
    }

    async fn read(&self, place: &Place, name: &str) -> Result<Vec<u8>, StoreError> {
        let path = join_remote_path(&self.path(place), name);
        let mut out = Limited(Vec::new());
        in_time(self.sftp.download_stream(&path, &mut out, |_| {})).await?;
        Ok(out.0)
    }

    async fn add(&self, place: &Place, name: &str, bytes: &[u8]) -> Result<(), StoreError> {
        let dir = self.path(place);
        let path = join_remote_path(&dir, name);
        if in_time(self.sftp.stat(&path)).await.is_ok() {
            return Ok(());
        }
        let part = join_remote_path(&dir, &format!("{name}.{}.tmp", Uuid::new_v4()));
        let cancel = CancelFlag::default();
        let mut reader = bytes;
        let size = Some(bytes.len() as u64);
        let upload = self
            .sftp
            .upload_stream(&part, &mut reader, size, &cancel, |_| {});
        let moved = async {
            in_time(upload).await?;
            in_time(self.sftp.rename(&part, &path)).await
        }
        .await;
        if moved.is_err() {
            let _ = in_time(self.sftp.remove_file(&part)).await;
        }
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_for_requests_stays_below_the_others() {
        let folder = |name: &str| {
            let mut login = SftpLogin::default();
            login.username = name.into();
            request_folder(Some(&login), "CODE")
        };
        assert_eq!(folder("ayse"), "ayse");
        assert_eq!(folder("FIRMA\\ayse"), "FIRMA_ayse");
        assert_eq!(folder("../liste"), ".._liste");
        for none in ["", "..", "."] {
            assert_eq!(folder(none), "CODE");
        }
        assert_eq!(request_folder(None, "CODE"), "CODE");
    }

    #[tokio::test]
    async fn a_folder_only_grows() {
        let dir = std::env::temp_dir().join(format!("rr-team-{}", Uuid::new_v4()));
        let store = FolderStore(dir.clone());
        assert!(matches!(
            store.list(&Place::List).await,
            Err(StoreError::NotFound(_))
        ));
        assert!(store.add(&Place::List, "a", b"1").await.is_err());
        store.prepare(&Place::List).await.unwrap();
        store.add(&Place::List, "a", b"1").await.unwrap();
        store.add(&Place::List, "a", b"2").await.unwrap();
        assert_eq!(store.read(&Place::List, "a").await.unwrap(), b"1");
        let names: Vec<_> = store.list(&Place::List).await.unwrap();
        assert_eq!(names.len(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
