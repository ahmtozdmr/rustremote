//! Async SSH2 session manager (`russh`) supporting PTY shells and multiplexed SFTP.

use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::client::{self, AuthResult, Handle};
use russh::keys::{decode_secret_key, load_secret_key, HashAlg, PrivateKeyWithHashAlg, PublicKey};
use russh::{ChannelMsg, Disconnect};
use tokio::sync::mpsc;
use zeroize::Zeroizing;

use crate::error::{ProtoSshError, Result};
use crate::sftp::SftpClient;

/// Credentials used to authenticate an SSH2 session.
///
/// Secrets are wrapped in [`Zeroizing`] and redacted from [`fmt::Debug`].
#[derive(Clone)]
pub enum SshCredentials {
    /// Password authentication.
    Password(Zeroizing<String>),
    /// Private key loaded from a local file path.
    PrivateKeyFile {
        /// Filesystem path to the private key.
        path: PathBuf,
        /// Optional passphrase protecting the key file.
        passphrase: Option<Zeroizing<String>>,
    },
    /// Private key supplied as PEM/OpenSSH text in memory.
    PrivateKeyPem {
        /// Private key PEM text.
        pem: Zeroizing<String>,
        /// Optional passphrase protecting the key.
        passphrase: Option<Zeroizing<String>>,
    },
}

impl fmt::Debug for SshCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Password(_) => f.write_str("SshCredentials::Password(***)"),
            Self::PrivateKeyFile { path, passphrase } => f
                .debug_struct("PrivateKeyFile")
                .field("path", path)
                .field("passphrase", &passphrase.as_ref().map(|_| "***"))
                .finish(),
            Self::PrivateKeyPem { passphrase, .. } => f
                .debug_struct("PrivateKeyPem")
                .field("pem", &"***")
                .field("passphrase", &passphrase.as_ref().map(|_| "***"))
                .finish(),
        }
    }
}

/// Host key verification policy for incoming SSH server keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostKeyPolicy {
    /// Accept any host key (e.g. first-connect prompt or lab environments).
    AcceptAny,
    /// Accept only when the server key's SHA-256 fingerprint matches this exact string.
    PinnedSha256(String),
}

impl HostKeyPolicy {
    /// Return `true` if `fingerprint` satisfies this policy.
    pub fn accepts(&self, fingerprint: &str) -> bool {
        match self {
            Self::AcceptAny => true,
            Self::PinnedSha256(expected) => expected == fingerprint,
        }
    }
}

/// Parameters required to establish an [`SshSession`].
#[derive(Clone)]
pub struct SshConnectConfig {
    /// Hostname or IP address.
    pub host: String,
    /// SSH TCP port (normally `22`).
    pub port: u16,
    /// Login username.
    pub username: String,
    /// Authentication credentials (redacted in `Debug`).
    pub credentials: SshCredentials,
    /// Host key verification policy.
    pub host_key_policy: HostKeyPolicy,
    /// TCP + SSH handshake timeout.
    pub connect_timeout: Duration,
    /// Optional SSH keepalive interval.
    pub keepalive_interval: Option<Duration>,
}

impl fmt::Debug for SshConnectConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SshConnectConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("credentials", &self.credentials)
            .field("host_key_policy", &self.host_key_policy)
            .field("connect_timeout", &self.connect_timeout)
            .field("keepalive_interval", &self.keepalive_interval)
            .finish()
    }
}

/// Events emitted by an active SSH PTY shell channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalEvent {
    /// Standard output bytes from the remote shell.
    Data(Vec<u8>),
    /// Extended/stderr output bytes from the remote shell.
    ExtendedData(Vec<u8>),
    /// Remote process exited with a status code.
    ExitStatus(u32),
    /// Remote side signaled EOF.
    Eof,
    /// Channel closed.
    Closed,
}

enum TerminalCmd {
    Data(Vec<u8>),
    Resize { cols: u32, rows: u32 },
    Close,
}

/// Handle for sending input, PTY resize requests, and close commands to an SSH shell.
#[derive(Debug, Clone)]
pub struct SshTerminal {
    tx: mpsc::Sender<TerminalCmd>,
}

impl SshTerminal {
    /// Send raw bytes to the remote shell stdin.
    pub async fn send(&self, data: &[u8]) -> Result<()> {
        self.tx
            .send(TerminalCmd::Data(data.to_vec()))
            .await
            .map_err(|_| ProtoSshError::ChannelClosed)
    }

    /// Resize the remote PTY window.
    pub async fn resize(&self, cols: u32, rows: u32) -> Result<()> {
        self.tx
            .send(TerminalCmd::Resize { cols, rows })
            .await
            .map_err(|_| ProtoSshError::ChannelClosed)
    }

    /// Close the shell channel (leaves the parent [`SshSession`] open for SFTP/other tabs).
    pub async fn close(&self) -> Result<()> {
        let _ = self.tx.send(TerminalCmd::Close).await;
        Ok(())
    }
}

struct ClientHandler {
    policy: HostKeyPolicy,
    rejected_fingerprint: Arc<Mutex<Option<String>>>,
}

impl client::Handler for ClientHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKey,
    ) -> std::result::Result<bool, Self::Error> {
        let fingerprint = server_public_key.fingerprint(HashAlg::Sha256).to_string();
        if self.policy.accepts(&fingerprint) {
            Ok(true)
        } else {
            tracing::warn!(fingerprint = %fingerprint, "ssh host key rejected");
            if let Ok(mut slot) = self.rejected_fingerprint.lock() {
                *slot = Some(fingerprint);
            }
            Ok(false)
        }
    }
}

/// An authenticated SSH2 session that multiplexes terminal and SFTP channels.
pub struct SshSession {
    handle: Arc<Handle<ClientHandler>>,
}

impl fmt::Debug for SshSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SshSession").finish_non_exhaustive()
    }
}

impl SshSession {
    /// Connect and authenticate against an SSH2 server.
    pub async fn connect(config: SshConnectConfig) -> Result<Self> {
        if config.host.trim().is_empty() {
            return Err(ProtoSshError::InvalidConfig("host must not be empty"));
        }
        if config.username.trim().is_empty() {
            return Err(ProtoSshError::InvalidConfig("username must not be empty"));
        }

        let russh_cfg = Arc::new(client::Config {
            keepalive_interval: config.keepalive_interval,
            ..client::Config::default()
        });

        let rejected = Arc::new(Mutex::new(None));
        let handler = ClientHandler {
            policy: config.host_key_policy,
            rejected_fingerprint: Arc::clone(&rejected),
        };

        let mut handle = tokio::time::timeout(
            config.connect_timeout,
            client::connect(russh_cfg, (config.host.as_str(), config.port), handler),
        )
        .await
        .map_err(|_| ProtoSshError::Timeout)?
        .map_err(|err| {
            if let Ok(slot) = rejected.lock() {
                if let Some(fp) = slot.clone() {
                    return ProtoSshError::HostKeyRejected {
                        host: config.host.clone(),
                        fingerprint: fp,
                    };
                }
            }
            ProtoSshError::Ssh(err.to_string())
        })?;

        let auth_result = match &config.credentials {
            SshCredentials::Password(password) => handle
                .authenticate_password(&config.username, password.as_str())
                .await
                .map_err(|err| ProtoSshError::Ssh(err.to_string()))?,
            SshCredentials::PrivateKeyFile { path, passphrase } => {
                let key = load_secret_key(path, passphrase.as_deref().map(String::as_str))
                    .map_err(|_| ProtoSshError::AuthFailed("failed to load private key file"))?;
                let hash_alg = handle
                    .best_supported_rsa_hash()
                    .await
                    .map_err(|err| ProtoSshError::Ssh(err.to_string()))?
                    .flatten();
                handle
                    .authenticate_publickey(
                        &config.username,
                        PrivateKeyWithHashAlg::new(Arc::new(key), hash_alg),
                    )
                    .await
                    .map_err(|err| ProtoSshError::Ssh(err.to_string()))?
            }
            SshCredentials::PrivateKeyPem { pem, passphrase } => {
                let key =
                    decode_secret_key(pem.as_str(), passphrase.as_deref().map(String::as_str))
                        .map_err(|_| {
                            ProtoSshError::AuthFailed("failed to decode private key PEM")
                        })?;
                let hash_alg = handle
                    .best_supported_rsa_hash()
                    .await
                    .map_err(|err| ProtoSshError::Ssh(err.to_string()))?
                    .flatten();
                handle
                    .authenticate_publickey(
                        &config.username,
                        PrivateKeyWithHashAlg::new(Arc::new(key), hash_alg),
                    )
                    .await
                    .map_err(|err| ProtoSshError::Ssh(err.to_string()))?
            }
        };

        if !matches!(auth_result, AuthResult::Success) {
            return Err(ProtoSshError::AuthFailed("server rejected credentials"));
        }

        tracing::debug!(host = %config.host, port = config.port, "ssh session authenticated");
        Ok(Self {
            handle: Arc::new(handle),
        })
    }

    /// Open a PTY shell channel multiplexed over this SSH session.
    pub async fn open_terminal(
        &self,
        term: &str,
        cols: u32,
        rows: u32,
    ) -> Result<(SshTerminal, mpsc::Receiver<TerminalEvent>)> {
        let mut channel = self
            .handle
            .channel_open_session()
            .await
            .map_err(|err| ProtoSshError::Ssh(err.to_string()))?;

        channel
            .request_pty(false, term, cols, rows, 0, 0, &[])
            .await
            .map_err(|err| ProtoSshError::Ssh(err.to_string()))?;
        channel
            .request_shell(false)
            .await
            .map_err(|err| ProtoSshError::Ssh(err.to_string()))?;

        let (cmd_tx, mut cmd_rx) = mpsc::channel::<TerminalCmd>(64);
        let (evt_tx, evt_rx) = mpsc::channel::<TerminalEvent>(128);

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    msg = channel.wait() => {
                        match msg {
                            Some(ChannelMsg::Data { data }) => {
                                if evt_tx.send(TerminalEvent::Data(data.to_vec())).await.is_err() {
                                    break;
                                }
                            }
                            Some(ChannelMsg::ExtendedData { data, .. }) => {
                                if evt_tx.send(TerminalEvent::ExtendedData(data.to_vec())).await.is_err() {
                                    break;
                                }
                            }
                            Some(ChannelMsg::ExitStatus { exit_status }) => {
                                let _ = evt_tx.send(TerminalEvent::ExitStatus(exit_status)).await;
                            }
                            Some(ChannelMsg::Eof) => {
                                let _ = evt_tx.send(TerminalEvent::Eof).await;
                            }
                            Some(ChannelMsg::Close) | None => {
                                let _ = evt_tx.send(TerminalEvent::Closed).await;
                                break;
                            }
                            Some(_) => {}
                        }
                    }
                    cmd = cmd_rx.recv() => {
                        match cmd {
                            Some(TerminalCmd::Data(data)) => {
                                if channel.data(data.as_slice()).await.is_err() {
                                    break;
                                }
                            }
                            Some(TerminalCmd::Resize { cols, rows }) => {
                                if channel.window_change(cols, rows, 0, 0).await.is_err() {
                                    break;
                                }
                            }
                            Some(TerminalCmd::Close) | None => {
                                let _ = channel.eof().await;
                                let _ = channel.close().await;
                                break;
                            }
                        }
                    }
                }
            }
        });

        Ok((SshTerminal { tx: cmd_tx }, evt_rx))
    }

    /// Open a multiplexed SFTP subsystem channel over the existing SSH session
    /// with zero extra TCP connection or authentication overhead.
    pub async fn open_sftp(&self) -> Result<SftpClient> {
        let channel = self
            .handle
            .channel_open_session()
            .await
            .map_err(|err| ProtoSshError::Ssh(err.to_string()))?;
        channel
            .request_subsystem(true, "sftp")
            .await
            .map_err(|err| ProtoSshError::Sftp(err.to_string()))?;
        SftpClient::from_stream(channel.into_stream()).await
    }

    /// Check whether the server offers SFTP, on a channel of its own.
    ///
    /// Never fails and never touches the shell channel: a refused channel or
    /// subsystem, a broken answer or `limit` running out all mean `false`.
    pub async fn probe_sftp(&self, limit: Duration) -> bool {
        let deadline = tokio::time::Instant::now() + limit;
        let handle = Arc::clone(&self.handle);
        let mut opening = tokio::spawn(async move { handle.channel_open_session().await });
        let mut channel = match tokio::time::timeout_at(deadline, &mut opening).await {
            Ok(Ok(Ok(channel))) => channel,
            Ok(_) => return false,
            Err(_) => {
                // Close the channel if the server still opens it later.
                tokio::spawn(async move {
                    if let Ok(Ok(channel)) = opening.await {
                        let _ = channel.close().await;
                    }
                });
                return false;
            }
        };
        let supported = tokio::time::timeout_at(deadline, sftp_handshake(&mut channel))
            .await
            .unwrap_or(false);
        let _ = tokio::time::timeout(Duration::from_secs(1), channel.close()).await;
        tracing::debug!(supported, "sftp probe finished");
        supported
    }

    /// Gracefully disconnect the underlying SSH2 transport session.
    pub async fn disconnect(&self) -> Result<()> {
        self.handle
            .disconnect(Disconnect::ByApplication, "", "en")
            .await
            .map_err(|err| ProtoSshError::Ssh(err.to_string()))
    }
}

/// Start the SFTP subsystem and exchange `SSH_FXP_INIT` / `SSH_FXP_VERSION`.
async fn sftp_handshake(channel: &mut russh::Channel<client::Msg>) -> bool {
    // Packet length 5, type SSH_FXP_INIT (1), protocol version 3.
    const INIT: [u8; 9] = [0, 0, 0, 5, 1, 0, 0, 0, 3];
    const FXP_VERSION: u8 = 2;

    if channel.request_subsystem(true, "sftp").await.is_err() {
        return false;
    }
    let mut reply = Vec::new();
    loop {
        match channel.wait().await {
            Some(ChannelMsg::Success) => {
                if channel.data(&INIT[..]).await.is_err() {
                    return false;
                }
            }
            Some(ChannelMsg::Data { data }) => {
                reply.extend_from_slice(&data);
                // 4 length bytes, then the packet type.
                if let Some(kind) = reply.get(4) {
                    return *kind == FXP_VERSION;
                }
            }
            Some(ChannelMsg::Failure | ChannelMsg::Eof | ChannelMsg::Close) | None => return false,
            Some(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{HostKeyPolicy, SshConnectConfig, SshCredentials, SshSession, TerminalEvent};
    use russh::keys::ssh_key::rand_core::OsRng;
    use russh::keys::{Algorithm, PrivateKey};
    use russh::server::{self, Auth, Msg, Server as _, Session};
    use russh::{Channel, ChannelId};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;
    use zeroize::Zeroizing;

    #[test]
    fn debug_redacts_all_ssh_secrets() {
        let pw_cfg = SshConnectConfig {
            host: "example.com".into(),
            port: 22,
            username: "admin".into(),
            credentials: SshCredentials::Password(Zeroizing::new("top-secret-pw".into())),
            host_key_policy: HostKeyPolicy::AcceptAny,
            connect_timeout: Duration::from_secs(10),
            keepalive_interval: None,
        };
        assert!(!format!("{pw_cfg:?}").contains("top-secret-pw"));

        let pem_cred = SshCredentials::PrivateKeyPem {
            pem: Zeroizing::new("PRIVATE-KEY-MATERIAL".into()),
            passphrase: Some(Zeroizing::new("key-passphrase".into())),
        };
        let pem_dbg = format!("{pem_cred:?}");
        assert!(!pem_dbg.contains("PRIVATE-KEY-MATERIAL"));
        assert!(!pem_dbg.contains("key-passphrase"));

        let file_cred = SshCredentials::PrivateKeyFile {
            path: PathBuf::from("/tmp/id_ed25519"),
            passphrase: Some(Zeroizing::new("file-passphrase".into())),
        };
        assert!(!format!("{file_cred:?}").contains("file-passphrase"));
    }

    #[test]
    fn host_key_policy_matches_pinned_sha256() {
        assert!(HostKeyPolicy::AcceptAny.accepts("SHA256:abc"));
        let pinned = HostKeyPolicy::PinnedSha256("SHA256:expected".into());
        assert!(pinned.accepts("SHA256:expected"));
        assert!(!pinned.accepts("SHA256:other"));
    }

    /// How the test server treats SFTP.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Sftp {
        Works,
        RefusesSubsystem,
        RefusesSecondChannel,
        NeverAnswers,
        /// Accepts the subsystem but talks something else (a CLI banner).
        Garbage,
    }

    /// Echo shell on the first channel, `sftp` behaviour on the others.
    #[derive(Clone)]
    struct TestServer {
        sftp: Sftp,
        shell: Option<ChannelId>,
    }

    impl server::Server for TestServer {
        type Handler = Self;
        fn new_client(&mut self, _: Option<std::net::SocketAddr>) -> Self {
            self.clone()
        }
    }

    impl server::Handler for TestServer {
        type Error = russh::Error;

        async fn auth_password(&mut self, _: &str, _: &str) -> Result<Auth, Self::Error> {
            Ok(Auth::Accept)
        }

        async fn channel_open_session(
            &mut self,
            channel: Channel<Msg>,
            _: &mut Session,
        ) -> Result<bool, Self::Error> {
            if self.shell.is_none() {
                self.shell = Some(channel.id());
                return Ok(true);
            }
            Ok(self.sftp != Sftp::RefusesSecondChannel)
        }

        async fn subsystem_request(
            &mut self,
            id: ChannelId,
            name: &str,
            session: &mut Session,
        ) -> Result<(), Self::Error> {
            assert_eq!(name, "sftp");
            match self.sftp {
                Sftp::RefusesSubsystem => session.channel_failure(id),
                Sftp::NeverAnswers => Ok(()),
                _ => session.channel_success(id),
            }
        }

        async fn data(
            &mut self,
            id: ChannelId,
            data: &[u8],
            session: &mut Session,
        ) -> Result<(), Self::Error> {
            let reply = if self.shell == Some(id) {
                data.to_vec()
            } else if self.sftp == Sftp::Garbage {
                b"% Unknown command".to_vec()
            } else {
                assert_eq!(data, [0, 0, 0, 5, 1, 0, 0, 0, 3]);
                vec![0, 0, 0, 5, 2, 0, 0, 0, 3]
            };
            session.data(id, reply.into())
        }
    }

    async fn session_with(sftp: Sftp) -> SshSession {
        let key = PrivateKey::random(&mut OsRng, Algorithm::Ed25519).expect("host key");
        let config = Arc::new(server::Config {
            keys: vec![key],
            auth_rejection_time: Duration::ZERO,
            ..server::Config::default()
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let port = listener.local_addr().expect("addr").port();
        tokio::spawn(async move {
            let mut server = TestServer { sftp, shell: None };
            let _ = server.run_on_socket(config, &listener).await;
        });
        SshSession::connect(SshConnectConfig {
            host: "127.0.0.1".into(),
            port,
            username: "tester".into(),
            credentials: SshCredentials::Password(Zeroizing::new("pw".into())),
            host_key_policy: HostKeyPolicy::AcceptAny,
            connect_timeout: Duration::from_secs(10),
            keepalive_interval: None,
        })
        .await
        .expect("connect")
    }

    #[tokio::test]
    async fn sftp_probe_reports_support_and_keeps_the_shell_alive() {
        for (sftp, expected) in [
            (Sftp::Works, true),
            (Sftp::RefusesSubsystem, false),
            (Sftp::RefusesSecondChannel, false),
            (Sftp::NeverAnswers, false),
            (Sftp::Garbage, false),
        ] {
            let session = session_with(sftp).await;
            let (shell, mut events) = session.open_terminal("xterm", 80, 24).await.expect("shell");
            let supported = session.probe_sftp(Duration::from_millis(500)).await;
            assert_eq!(supported, expected, "{sftp:?}");

            shell.send(b"still here").await.expect("send");
            let echoed = tokio::time::timeout(Duration::from_secs(5), async {
                while let Some(event) = events.recv().await {
                    match event {
                        TerminalEvent::Data(data) => return data,
                        TerminalEvent::Closed => break,
                        _ => {}
                    }
                }
                Vec::new()
            })
            .await
            .expect("echo in time");
            assert_eq!(echoed, b"still here", "{sftp:?}");
        }
    }
}
