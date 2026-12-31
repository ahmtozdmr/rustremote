//! Async SSH2 session manager (`russh`) supporting PTY shells and multiplexed SFTP.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use russh::client::{self, AuthResult, Handle};
use russh::keys::{
    decode_secret_key, load_secret_key, Algorithm, HashAlg, PrivateKey, PrivateKeyWithHashAlg,
    PublicKeyOrCertificate,
};
use russh::{
    cipher, kex, mac, AlgorithmKind, Channel, ChannelId, ChannelMsg, ChannelOpenFailure,
    ChannelStream, Disconnect, MethodKind, Preferred,
};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use zeroize::Zeroizing;

use crate::agent;
use crate::docker::SudoAnswer;
use crate::error::{ProtoSshError, Result};
use crate::login::{self, LoginQuestions};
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
    /// The keys of an SSH agent. They never leave the agent, it only signs.
    Agent {
        /// Socket (Windows: named pipe) of one agent; `None` for the agents
        /// that run on this computer.
        socket: Option<PathBuf>,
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
            Self::Agent { socket } => f.debug_struct("Agent").field("socket", socket).finish(),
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
    /// TCP + SSH handshake timeout. The login after it has limits of its own.
    pub connect_timeout: Duration,
    /// Optional SSH keepalive interval.
    pub keepalive_interval: Option<Duration>,
    /// Refuse a server that needs CBC ciphers or SHA-1 anywhere, instead of
    /// falling back to them.
    pub modern_only: bool,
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
            .field("modern_only", &self.modern_only)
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

/// How a session agreed on its encryption keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyExchange {
    /// SSH name of the method (`curve25519-sha256`).
    pub algorithm: String,
    /// Also holds against a future quantum computer that decrypts recorded
    /// traffic.
    pub post_quantum: bool,
}

impl KeyExchange {
    fn named(algorithm: &str) -> Self {
        Self {
            algorithm: algorithm.to_owned(),
            post_quantum: ["mlkem", "sntrup"]
                .iter()
                .any(|family| algorithm.starts_with(family)),
        }
    }
}

struct ClientHandler {
    policy: HostKeyPolicy,
    rejected_fingerprint: Arc<Mutex<Option<String>>>,
    server_id: Arc<OnceLock<String>>,
    key_exchange: Arc<OnceLock<KeyExchange>>,
}

impl client::Handler for ClientHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_key: &PublicKeyOrCertificate,
    ) -> std::result::Result<bool, Self::Error> {
        // Host certificates are not asked for, so none may come.
        let PublicKeyOrCertificate::PublicKey { key, .. } = server_key else {
            return Ok(false);
        };
        let fingerprint = key.fingerprint(HashAlg::Sha256).to_string();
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

    async fn kex_done(
        &mut self,
        _shared_secret: Option<&[u8]>,
        names: &russh::Names,
        _session: &mut client::Session,
    ) -> std::result::Result<(), Self::Error> {
        let _ = self
            .key_exchange
            .get_or_init(|| KeyExchange::named(names.kex.as_ref()));
        Ok(())
    }

    async fn channel_open_confirmation(
        &mut self,
        _id: ChannelId,
        _max_packet_size: u32,
        _window_size: u32,
        session: &mut client::Session,
    ) -> std::result::Result<(), Self::Error> {
        let _ = self
            .server_id
            .get_or_init(|| printable(session.remote_sshid()));
        Ok(())
    }
}

/// Identification line of a server (`SSH-2.0-HUAWEI-1.5`), safe to show.
fn printable(id: &[u8]) -> String {
    id.iter()
        .filter(|b| (0x20..0x7f).contains(*b))
        .take(255)
        .map(|b| char::from(*b))
        .collect()
}

/// Key exchanges tried only with a server that offers none of russh's defaults,
/// strongest first. The NIST curves and the SHA-512 groups are fine, russh merely
/// leaves them out.
const FALLBACK_KEX: &[kex::Name] = &[
    kex::DH_G18_SHA512,
    kex::DH_G17_SHA512,
    kex::DH_G16_SHA512,
    kex::DH_G15_SHA512,
    kex::ECDH_SHA2_NISTP256,
    kex::ECDH_SHA2_NISTP384,
    kex::ECDH_SHA2_NISTP521,
    kex::DH_G14_SHA1,
    kex::DH_GEX_SHA1,
    kex::DH_G1_SHA1,
];

/// The [`FALLBACK_KEX`] entries that are considered weak today.
const WEAK_KEX: &[kex::Name] = &[kex::DH_G14_SHA1, kex::DH_GEX_SHA1, kex::DH_G1_SHA1];

/// The [`FALLBACK_KEX`] entries that are up to date.
fn modern_kex() -> impl Iterator<Item = kex::Name> {
    let entries = FALLBACK_KEX.iter().copied();
    entries.filter(|name| !WEAK_KEX.contains(name))
}

/// Ciphers tried only with a server that offers no CTR, GCM or ChaCha20 mode.
const FALLBACK_CIPHERS: &[cipher::Name] = &[
    cipher::AES_256_CBC,
    cipher::AES_192_CBC,
    cipher::AES_128_CBC,
];

/// Integrity checks tried only with a server that offers no SHA-2 one. Not
/// counted as weak: the known attacks on SHA-1 do not reach its HMAC.
const FALLBACK_MACS: &[mac::Name] = &[mac::HMAC_SHA1_ETM, mac::HMAC_SHA1];

/// Whether the server ended a connection it had taken; refusing it is another error.
fn hung_up(err: &russh::Error) -> bool {
    use std::io::ErrorKind;
    match err {
        russh::Error::HUP | russh::Error::Disconnect => true,
        russh::Error::IO(err) => matches!(
            err.kind(),
            ErrorKind::ConnectionReset
                | ErrorKind::ConnectionAborted
                | ErrorKind::BrokenPipe
                | ErrorKind::UnexpectedEof
        ),
        _ => false,
    }
}

/// A signature with SHA-1. russh has it in its defaults, as the last choice.
const RSA_SHA1: Algorithm = Algorithm::Rsa { hash: None };

/// Algorithms outside russh's defaults that one server turned out to need.
#[derive(Default)]
struct Fallback {
    /// Nothing outdated is used, however little the server offers.
    modern_only: bool,
    kex: bool,
    cipher: bool,
    mac: bool,
    /// Weak algorithms in use, by their SSH names.
    weak: Vec<String>,
}

impl Fallback {
    fn new(modern_only: bool) -> Self {
        Self {
            modern_only,
            ..Self::default()
        }
    }

    /// The outdated algorithm that a failed negotiation was about, if it would
    /// have succeeded with it.
    fn refused(&self, err: &russh::Error) -> Option<String> {
        let russh::Error::NoCommonAlgo { kind, theirs, .. } = err else {
            return None;
        };
        if !self.modern_only {
            return None;
        }
        let outdated: Vec<&str> = match kind {
            AlgorithmKind::Kex => WEAK_KEX.iter().map(AsRef::as_ref).collect(),
            AlgorithmKind::Cipher => FALLBACK_CIPHERS.iter().map(AsRef::as_ref).collect(),
            AlgorithmKind::Mac => FALLBACK_MACS.iter().map(AsRef::as_ref).collect(),
            AlgorithmKind::Key => vec![RSA_SHA1.as_str()],
            _ => Vec::new(),
        };
        let name = outdated
            .into_iter()
            .find(|name| theirs.iter().any(|t| t == name));
        name.map(str::to_owned)
    }

    /// React to a failed negotiation. `true` if another attempt can succeed.
    fn widen(&mut self, err: &russh::Error) -> bool {
        let russh::Error::NoCommonAlgo { kind, theirs, .. } = err else {
            return false;
        };
        let offered = |name: &str| theirs.iter().any(|t| t == name);
        if self.modern_only {
            // Only the key exchanges have entries that are up to date.
            let kex = matches!(kind, AlgorithmKind::Kex) && !self.kex;
            self.kex |= kex && modern_kex().any(|name| offered(name.as_ref()));
            return kex && self.kex;
        }
        match kind {
            AlgorithmKind::Kex if !self.kex => {
                let Some(name) = FALLBACK_KEX.iter().find(|n| offered(n.as_ref())) else {
                    return false;
                };
                self.kex = true;
                if WEAK_KEX.contains(name) {
                    self.weak.push(name.as_ref().to_owned());
                }
                true
            }
            AlgorithmKind::Cipher if !self.cipher => {
                let Some(name) = FALLBACK_CIPHERS.iter().find(|n| offered(n.as_ref())) else {
                    return false;
                };
                self.cipher = true;
                self.weak.push(name.as_ref().to_owned());
                true
            }
            AlgorithmKind::Mac if !self.mac => {
                self.mac = FALLBACK_MACS.iter().any(|n| offered(n.as_ref()));
                self.mac
            }
            _ => false,
        }
    }

    /// Client settings; the fallback algorithms come after all the defaults.
    fn client_config(&self, keepalive: Option<Duration>) -> Result<client::Config> {
        let mut config = client::Config::default();
        config.keepalive_interval = keepalive;
        config.preferred = Preferred::DEFAULT;
        // russh also lists the markers only servers send. A server with nothing but
        // old key exchanges would then "agree" on such a marker: "Unknown algorithm".
        config.preferred.kex.to_mut().retain(|name| {
            *name != kex::EXTENSION_SUPPORT_AS_SERVER
                && *name != kex::EXTENSION_OPENSSH_STRICT_KEX_AS_SERVER
        });
        if self.modern_only {
            config
                .preferred
                .key
                .to_mut()
                .retain(|name| *name != RSA_SHA1);
            if self.kex {
                config.preferred.kex.to_mut().extend(modern_kex());
            }
            return Ok(config);
        }
        if self.kex {
            config.preferred.kex.to_mut().extend(FALLBACK_KEX);
            // Old devices often have no group above 2048 bits, russh's default wants 3072.
            config.gex = client::GexParams::new(2048, 2048, 8192)
                .map_err(|err| ProtoSshError::Ssh(err.to_string()))?;
        }
        if self.cipher {
            config.preferred.cipher.to_mut().extend(FALLBACK_CIPHERS);
        }
        if self.mac {
            config.preferred.mac.to_mut().extend(FALLBACK_MACS);
        }
        Ok(config)
    }
}

/// What an RSA key may sign the login with.
pub(crate) enum RsaSignature {
    /// This hash, `None` = SHA-1.
    With(Option<HashAlg>),
    /// The server takes only SHA-1, which is not allowed.
    OnlyOutdated,
}

impl RsaSignature {
    pub(crate) async fn of<H: client::Handler>(
        handle: &Handle<H>,
        modern_only: bool,
    ) -> Result<Self> {
        let best = login::answered(handle.best_supported_rsa_hash())
            .await?
            .map_err(|err| ProtoSshError::Ssh(err.to_string()))?;
        Ok(match best {
            Some(None) if modern_only => Self::OnlyOutdated,
            // It did not say; one that does not know SHA-2 refuses the key.
            None if modern_only => Self::With(Some(HashAlg::Sha256)),
            best => Self::With(best.flatten()),
        })
    }

    pub(crate) fn refused() -> ProtoSshError {
        ProtoSshError::OnlyOutdated(RSA_SHA1.as_str().to_owned())
    }
}

async fn login_with_key(
    handle: &mut Handle<ClientHandler>,
    config: &SshConnectConfig,
    key: PrivateKey,
) -> Result<AuthResult> {
    let hash = match RsaSignature::of(handle, config.modern_only).await? {
        RsaSignature::With(hash) => hash,
        RsaSignature::OnlyOutdated if key.algorithm().is_rsa() => {
            return Err(RsaSignature::refused())
        }
        RsaSignature::OnlyOutdated => None,
    };
    let key = PrivateKeyWithHashAlg::new(Arc::new(key), hash);
    login::answered(handle.authenticate_publickey(&config.username, key))
        .await?
        .map_err(|err| ProtoSshError::Ssh(err.to_string()))
}

/// An authenticated SSH2 session that multiplexes terminal and SFTP channels.
pub struct SshSession {
    handle: Arc<Handle<ClientHandler>>,
    peer: Option<IpAddr>,
    weak_algorithms: Vec<String>,
    server_id: Arc<OnceLock<String>>,
    key_exchange: Arc<OnceLock<KeyExchange>>,
    /// The jump server this one goes through stays connected as long.
    _via: Option<Arc<SshSession>>,
}

impl fmt::Debug for SshSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SshSession").finish_non_exhaustive()
    }
}

impl SshSession {
    /// Connect and authenticate against an SSH2 server. A login that needs more
    /// than the credentials in `config` fails.
    pub async fn connect(config: SshConnectConfig) -> Result<Self> {
        Self::connect_asking(config, None).await
    }

    /// Like [`SshSession::connect`]; what the server asks during the login and the
    /// credentials do not answer goes to `questions`.
    pub async fn connect_asking(
        config: SshConnectConfig,
        questions: Option<LoginQuestions>,
    ) -> Result<Self> {
        Self::connect_through(config, questions, None).await
    }

    /// Like [`SshSession::connect_asking`], over a connection that the server of
    /// the session `via` makes. The host key is still that of `config.host`.
    pub async fn connect_through(
        config: SshConnectConfig,
        questions: Option<LoginQuestions>,
        via: Option<Arc<SshSession>>,
    ) -> Result<Self> {
        if config.host.trim().is_empty() {
            return Err(ProtoSshError::InvalidConfig("host must not be empty"));
        }
        if config.username.trim().is_empty() {
            return Err(ProtoSshError::InvalidConfig("username must not be empty"));
        }

        // Without a key there is no need to bother the server.
        let agents = match &config.credentials {
            SshCredentials::Agent { socket } => agent::open_with_keys(socket.as_deref()).await?,
            _ => Vec::new(),
        };

        let rejected = Arc::new(Mutex::new(None));
        let server_id = Arc::new(OnceLock::new());
        let key_exchange = Arc::new(OnceLock::new());
        let mut fallback = Fallback::new(config.modern_only);
        let mut peer = None;
        let mut handle = loop {
            let handler = ClientHandler {
                policy: config.host_key_policy.clone(),
                rejected_fingerprint: Arc::clone(&rejected),
                server_id: Arc::clone(&server_id),
                key_exchange: Arc::clone(&key_exchange),
            };
            let client_config = Arc::new(fallback.client_config(config.keepalive_interval)?);
            let connected = tokio::time::timeout(
                config.connect_timeout,
                // As `client::connect`, which does not tell the address.
                async {
                    if let Some(via) = &via {
                        let from = (Ipv4Addr::LOCALHOST, 0).into();
                        let stream = via.open_forward(&config.host, config.port, from).await?;
                        let connect = client::connect_stream(client_config, stream, handler);
                        return Ok::<_, ProtoSshError>(connect.await);
                    }
                    let host = (config.host.as_str(), config.port);
                    let socket = match TcpStream::connect(host).await {
                        Ok(socket) => socket,
                        Err(err) => return Ok(Err(russh::Error::IO(err))),
                    };
                    peer = socket.peer_addr().ok().map(|addr| addr.ip().to_canonical());
                    Ok(client::connect_stream(client_config, socket, handler).await)
                },
            )
            .await
            .map_err(|_| ProtoSshError::Timeout)??;
            let err = match connected {
                Ok(handle) => break handle,
                Err(err) => err,
            };
            if let Some(fingerprint) = rejected.lock().ok().and_then(|slot| slot.clone()) {
                return Err(ProtoSshError::HostKeyRejected {
                    host: config.host,
                    fingerprint,
                });
            }
            // Negotiation fails before any credential is sent, so trying again is safe.
            if !fallback.widen(&err) {
                return Err(if let Some(outdated) = fallback.refused(&err) {
                    ProtoSshError::OnlyOutdated(outdated)
                } else if hung_up(&err) {
                    ProtoSshError::ClosedBeforeLogin(err.to_string())
                } else {
                    ProtoSshError::Ssh(err.to_string())
                });
            }
        };

        let auth_result = match &config.credentials {
            SshCredentials::Password(password) => {
                login::answered(handle.authenticate_password(&config.username, password.as_str()))
                    .await?
                    .map_err(|err| ProtoSshError::Ssh(err.to_string()))?
            }
            SshCredentials::PrivateKeyFile { path, passphrase } => {
                let key = load_secret_key(path, passphrase.as_deref().map(String::as_str))
                    .map_err(|_| ProtoSshError::AuthFailed("failed to load private key file"))?;
                login_with_key(&mut handle, &config, key).await?
            }
            SshCredentials::PrivateKeyPem { pem, passphrase } => {
                let key =
                    decode_secret_key(pem.as_str(), passphrase.as_deref().map(String::as_str))
                        .map_err(|_| {
                            ProtoSshError::AuthFailed("failed to decode private key PEM")
                        })?;
                login_with_key(&mut handle, &config, key).await?
            }
            SshCredentials::Agent { .. } => {
                agent::authenticate(&mut handle, &config.username, agents, config.modern_only)
                    .await?
            }
        };

        if let AuthResult::Failure {
            remaining_methods,
            partial_success,
        } = auth_result
        {
            let password = match &config.credentials {
                // Accepted as the first of two steps: not given out again.
                SshCredentials::Password(password) if !partial_success => Some(password),
                _ => None,
            };
            // A rejected password is not tried a second time on another way.
            let not_tried =
                password.is_some() && !remaining_methods.contains(&MethodKind::Password);
            if !remaining_methods.contains(&MethodKind::KeyboardInteractive)
                || !(partial_success || not_tried)
            {
                return Err(ProtoSshError::AuthFailed("server rejected credentials"));
            }
            login::keyboard_interactive(
                &mut handle,
                &config.username,
                password,
                questions.as_ref(),
            )
            .await?;
        }

        tracing::debug!(host = %config.host, port = config.port, "ssh session authenticated");
        if !fallback.weak.is_empty() {
            tracing::warn!(
                host = %config.host,
                port = config.port,
                algorithms = %fallback.weak.join(", "),
                "ssh server offers only outdated algorithms"
            );
        }
        Ok(Self {
            handle: Arc::new(handle),
            peer,
            weak_algorithms: fallback.weak,
            server_id,
            key_exchange,
            _via: via,
        })
    }

    /// How the server names itself (`SSH-2.0-OpenSSH_9.2p1 Debian-2`). Known
    /// once a channel is open, at the latest with its first output.
    pub fn server_id(&self) -> Option<&str> {
        self.server_id.get().map(String::as_str)
    }

    /// The address this session is connected to, which the host name stands for.
    pub fn peer(&self) -> Option<IpAddr> {
        self.peer
    }

    /// How the encryption keys of this session were agreed on.
    pub fn key_exchange(&self) -> Option<&KeyExchange> {
        self.key_exchange.get()
    }

    /// Outdated algorithms used because the server offers nothing newer
    /// (SSH names, empty for an up-to-date server).
    pub fn weak_algorithms(&self) -> &[String] {
        &self.weak_algorithms
    }

    /// Open a channel for one command or shell.
    pub(crate) async fn open_channel(&self) -> Result<Channel<client::Msg>> {
        self.handle
            .channel_open_session()
            .await
            .map_err(|err| ProtoSshError::Ssh(err.to_string()))
    }

    /// Let the server connect to `host:port` for the program at `from`.
    pub(crate) async fn open_forward(
        &self,
        host: &str,
        port: u16,
        from: SocketAddr,
    ) -> Result<ChannelStream<client::Msg>> {
        let opened = self.handle.channel_open_direct_tcpip(
            host,
            u32::from(port),
            from.ip().to_string(),
            u32::from(from.port()),
        );
        match opened.await {
            Ok(channel) => Ok(channel.into_stream()),
            Err(russh::Error::ChannelOpenFailure(ChannelOpenFailure::ConnectFailed)) => {
                Err(ProtoSshError::ForwardUnreachable)
            }
            Err(russh::Error::ChannelOpenFailure(
                ChannelOpenFailure::AdministrativelyProhibited
                | ChannelOpenFailure::UnknownChannelType,
            )) => Err(ProtoSshError::ForwardDenied),
            Err(err) => Err(ProtoSshError::Ssh(err.to_string())),
        }
    }

    /// Whether the server gets a connection to `host:port`, within `limit`.
    pub async fn reaches(&self, host: &str, port: u16, limit: Duration) -> Result<()> {
        let from = (Ipv4Addr::LOCALHOST, 0).into();
        tokio::time::timeout(limit, self.open_forward(host, port, from))
            .await
            .map_err(|_| ProtoSshError::Timeout)?
            .map(drop)
    }

    /// Whether the server still answers, within `limit`. A network that is gone
    /// closes nothing.
    pub async fn answers(&self, limit: Duration) -> bool {
        let ping = tokio::time::timeout(limit, self.handle.send_ping()).await;
        matches!(ping, Ok(Ok(())))
    }

    /// Whether the connection to the server has ended.
    pub fn is_closed(&self) -> bool {
        self.handle.is_closed()
    }

    /// Open a PTY shell channel multiplexed over this SSH session.
    pub async fn open_terminal(
        &self,
        term: &str,
        cols: u32,
        rows: u32,
    ) -> Result<(SshTerminal, mpsc::Receiver<TerminalEvent>)> {
        self.open_pty(None, None, term, cols, rows).await
    }

    /// A terminal with `command` instead of the login shell. `sudo` answers the
    /// question for a password it may begin with.
    pub(crate) async fn open_command(
        &self,
        command: &str,
        sudo: Option<SudoAnswer>,
        term: &str,
        cols: u32,
        rows: u32,
    ) -> Result<(SshTerminal, mpsc::Receiver<TerminalEvent>)> {
        self.open_pty(Some(command), sudo, term, cols, rows).await
    }

    async fn open_pty(
        &self,
        command: Option<&str>,
        mut sudo: Option<SudoAnswer>,
        term: &str,
        cols: u32,
        rows: u32,
    ) -> Result<(SshTerminal, mpsc::Receiver<TerminalEvent>)> {
        let mut channel = self.open_channel().await?;

        channel
            .request_pty(false, term, cols, rows, 0, 0, &[])
            .await
            .map_err(|err| ProtoSshError::Ssh(err.to_string()))?;
        match command {
            Some(command) => channel.exec(false, command).await,
            None => channel.request_shell(false).await,
        }
        .map_err(|err| ProtoSshError::Ssh(err.to_string()))?;

        let (cmd_tx, mut cmd_rx) = mpsc::channel::<TerminalCmd>(64);
        let (evt_tx, evt_rx) = mpsc::channel::<TerminalEvent>(128);

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    msg = channel.wait() => {
                        match msg {
                            Some(ChannelMsg::Data { data }) => {
                                let mut data = data.to_vec();
                                if let Some(sudo) = &mut sudo {
                                    let (shown, typed) = sudo.output(data);
                                    data = shown;
                                    if let Some(typed) = typed {
                                        if channel.data(typed.as_slice()).await.is_err() {
                                            break;
                                        }
                                    }
                                }
                                if !data.is_empty() && evt_tx.send(TerminalEvent::Data(data)).await.is_err() {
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
                                if let Some(rest) = sudo.take().map(|mut sudo| sudo.end()) {
                                    let _ = evt_tx.send(TerminalEvent::Data(rest)).await;
                                }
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
        let channel = self.open_channel().await?;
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
async fn sftp_handshake(channel: &mut Channel<client::Msg>) -> bool {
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
    use super::{
        HostKeyPolicy, SshConnectConfig, SshCredentials, SshSession, TerminalEvent, RSA_SHA1,
    };
    use crate::error::ProtoSshError;
    use russh::keys::{Algorithm, HashAlg, PrivateKey};
    use russh::server::{self, Auth, Msg, Server as _, Session};
    use russh::{cipher, kex, mac, Channel, ChannelId, ChannelOpenFailure, Preferred};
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
            modern_only: false,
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
            reply: server::ChannelOpenHandle,
            _: &mut Session,
        ) -> Result<(), Self::Error> {
            if self.shell.is_none() {
                self.shell = Some(channel.id());
                reply.accept().await;
            } else if self.sftp == Sftp::RefusesSecondChannel {
                reply.reject(ChannelOpenFailure::ResourceShortage).await;
            } else {
                reply.accept().await;
            }
            Ok(())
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
            session.data(id, reply)
        }
    }

    async fn session_with(sftp: Sftp) -> SshSession {
        connect_to(sftp, Preferred::DEFAULT).await.expect("connect")
    }

    async fn connect_to(sftp: Sftp, preferred: Preferred) -> crate::error::Result<SshSession> {
        let password = SshCredentials::Password(Zeroizing::new("pw".into()));
        connect_as(sftp, preferred, Algorithm::Ed25519, password, false).await
    }

    async fn modern_only(preferred: Preferred) -> crate::error::Result<SshSession> {
        let password = SshCredentials::Password(Zeroizing::new("pw".into()));
        connect_as(Sftp::Works, preferred, Algorithm::Ed25519, password, true).await
    }

    async fn connect_as(
        sftp: Sftp,
        preferred: Preferred,
        host_key: Algorithm,
        credentials: SshCredentials,
        modern_only: bool,
    ) -> crate::error::Result<SshSession> {
        let key = PrivateKey::random(&mut rand::rng(), host_key).expect("host key");
        let mut config = server::Config::default();
        config.keys = vec![key];
        config.auth_rejection_time = Duration::ZERO;
        config.preferred = preferred;
        let config = Arc::new(config);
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
            credentials,
            host_key_policy: HostKeyPolicy::AcceptAny,
            connect_timeout: Duration::from_secs(10),
            keepalive_interval: None,
            modern_only,
        })
        .await
    }

    #[tokio::test]
    async fn the_address_behind_the_host_is_known() {
        let session = connect_to(Sftp::Works, Preferred::DEFAULT)
            .await
            .expect("connect");
        assert_eq!(session.peer(), Some([127, 0, 0, 1].into()));
    }

    #[tokio::test]
    async fn old_algorithms_are_used_only_when_nothing_newer_is_offered() {
        let old_kex = Preferred {
            kex: vec![
                kex::DH_G1_SHA1,
                kex::DH_G14_SHA1,
                kex::EXTENSION_OPENSSH_STRICT_KEX_AS_SERVER,
            ]
            .into(),
            ..Preferred::DEFAULT
        };
        let session = connect_to(Sftp::Works, old_kex)
            .await
            .expect("old key exchange");
        // The stronger one, although the server lists it last.
        assert_eq!(session.weak_algorithms(), ["diffie-hellman-group14-sha1"]);

        let old_switch = Preferred {
            kex: vec![kex::DH_G1_SHA1].into(),
            cipher: vec![cipher::AES_128_CBC].into(),
            mac: vec![mac::HMAC_SHA1].into(),
            ..Preferred::DEFAULT
        };
        let session = connect_to(Sftp::Works, old_switch)
            .await
            .expect("old switch");
        assert_eq!(
            session.weak_algorithms(),
            ["diffie-hellman-group1-sha1", "aes128-cbc"]
        );
        let _shell = session.open_terminal("xterm", 80, 24).await.expect("shell");
        assert!(session.probe_sftp(Duration::from_secs(5)).await);

        // A server with both kinds gets the modern ones.
        let mut both = Preferred::DEFAULT;
        both.kex.to_mut().insert(0, kex::DH_G14_SHA1);
        both.cipher.to_mut().insert(0, cipher::AES_128_CBC);
        let session = connect_to(Sftp::Works, both).await.expect("modern server");
        assert!(session.weak_algorithms().is_empty());
    }

    #[tokio::test]
    async fn outdated_algorithms_can_be_refused() {
        let kex = |name| Preferred {
            kex: vec![name].into(),
            ..Preferred::DEFAULT
        };
        let ctr_with = |name| Preferred {
            cipher: vec![cipher::AES_128_CTR].into(),
            mac: vec![name].into(),
            ..Preferred::DEFAULT
        };
        let cbc = Preferred {
            cipher: vec![cipher::AES_256_CBC].into(),
            ..Preferred::DEFAULT
        };
        for (server, name) in [
            (kex(kex::DH_G14_SHA1), "diffie-hellman-group14-sha1"),
            (kex(kex::DH_GEX_SHA1), "diffie-hellman-group-exchange-sha1"),
            (kex(kex::DH_G1_SHA1), "diffie-hellman-group1-sha1"),
            (cbc, "aes256-cbc"),
            (ctr_with(mac::HMAC_SHA1), "hmac-sha1"),
            (ctr_with(mac::HMAC_SHA1_ETM), "hmac-sha1-etm@openssh.com"),
        ] {
            connect_to(Sftp::Works, server.clone()).await.expect(name);
            let err = modern_only(server).await.expect_err(name);
            assert!(
                matches!(&err, ProtoSshError::OnlyOutdated(found) if found == name),
                "{name}: {err:?}"
            );
        }
        // Up to date, although russh does not offer them by itself.
        for name in [kex::DH_G16_SHA512, kex::ECDH_SHA2_NISTP256] {
            let session = modern_only(kex(name)).await;
            assert!(session.is_ok(), "{}: {session:?}", name.as_ref());
        }
        modern_only(Preferred::DEFAULT).await.expect("modern");
        let none = modern_only(kex(kex::NONE)).await.expect_err("nothing");
        assert!(matches!(none, ProtoSshError::Ssh(_)), "{none:?}");
    }

    #[tokio::test]
    async fn signatures_with_sha1_can_be_refused() {
        let password = || SshCredentials::Password(Zeroizing::new("pw".into()));
        let rsa = Algorithm::Rsa {
            hash: Some(HashAlg::Sha256),
        };
        let host_key = |key: &Algorithm| Preferred {
            key: vec![key.clone()].into(),
            ..Preferred::DEFAULT
        };
        let connect = |key: &Algorithm, login, modern_only| {
            connect_as(Sftp::Works, host_key(key), rsa.clone(), login, modern_only)
        };
        connect(&RSA_SHA1, password(), false).await.expect("old");
        let err = connect(&RSA_SHA1, password(), true).await;
        let err = err.expect_err("refused");
        assert!(
            matches!(&err, ProtoSshError::OnlyOutdated(found) if found == "ssh-rsa"),
            "{err:?}"
        );
        connect(&rsa, password(), true).await.expect("same key");

        // The key of the person, at a server that takes it with SHA-1 only.
        let mine = PrivateKey::random(&mut rand::rng(), rsa.clone()).expect("key");
        let pem = mine.to_openssh(Default::default()).expect("pem");
        let login = || SshCredentials::PrivateKeyPem {
            pem: pem.clone(),
            passphrase: None,
        };
        let server = Preferred {
            key: vec![Algorithm::Ed25519, RSA_SHA1].into(),
            ..Preferred::DEFAULT
        };
        let connect = |modern_only| {
            let ed25519 = Algorithm::Ed25519;
            connect_as(Sftp::Works, server.clone(), ed25519, login(), modern_only)
        };
        let err = connect(false).await.expect_err("unknown key");
        assert!(matches!(err, ProtoSshError::AuthFailed(_)), "{err:?}");
        let err = connect(true).await.expect_err("refused");
        assert!(matches!(err, ProtoSshError::OnlyOutdated(_)), "{err:?}");
    }

    #[tokio::test]
    async fn a_server_that_hangs_up_before_the_login_is_told_apart() {
        use tokio::io::AsyncWriteExt as _;

        let connect = |port| {
            SshSession::connect(SshConnectConfig {
                host: "127.0.0.1".into(),
                port,
                username: "tester".into(),
                credentials: SshCredentials::Password(Zeroizing::new("pw".into())),
                host_key_policy: HostKeyPolicy::AcceptAny,
                connect_timeout: Duration::from_secs(10),
                keepalive_interval: None,
                modern_only: false,
            })
        };
        // Full, and closed after the greeting.
        for greeting in ["", "SSH-2.0-HUAWEI-1.5\r\n"] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind");
            let port = listener.local_addr().expect("addr").port();
            tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.expect("accept");
                let _ = stream.write_all(greeting.as_bytes()).await;
            });
            let err = connect(port).await.expect_err("hung up");
            assert!(
                matches!(err, ProtoSshError::ClosedBeforeLogin(_)),
                "{greeting:?}: {err:?}"
            );
        }
        // Nobody listens: that is no server that hung up.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        drop(listener);
        let err = connect(port).await.expect_err("refused");
        assert!(matches!(err, ProtoSshError::Ssh(_)), "{err:?}");
    }

    /// Says nothing more once it has the login.
    struct SilentLogin;

    impl server::Handler for SilentLogin {
        type Error = russh::Error;

        async fn auth_password(&mut self, _: &str, _: &str) -> Result<Auth, Self::Error> {
            std::future::pending().await
        }
    }

    #[tokio::test]
    async fn a_server_that_never_answers_the_login_is_given_up() {
        let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).expect("host key");
        let mut config = server::Config::default();
        config.keys = vec![key];
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let port = listener.local_addr().expect("addr").port();
        tokio::spawn(async move {
            let (socket, _) = listener.accept().await.expect("accept");
            let _ = server::run_stream(Arc::new(config), socket, SilentLogin)
                .await
                .expect("handshake")
                .await;
        });
        let login = SshSession::connect(SshConnectConfig {
            host: "127.0.0.1".into(),
            port,
            username: "tester".into(),
            credentials: SshCredentials::Password(Zeroizing::new("pw".into())),
            host_key_policy: HostKeyPolicy::AcceptAny,
            connect_timeout: Duration::from_secs(10),
            keepalive_interval: None,
            modern_only: false,
        });
        let err = tokio::time::timeout(Duration::from_secs(20), login)
            .await
            .expect("does not wait for ever")
            .expect_err("no login");
        assert!(
            matches!(err, crate::error::ProtoSshError::Timeout),
            "{err:?}"
        );
    }

    /// russh's defaults left these out between 0.54 and 0.67; servers that offer
    /// nothing else have to stay reachable.
    #[tokio::test]
    async fn algorithms_russh_dropped_from_its_defaults_still_connect() {
        for kex in [
            kex::DH_G16_SHA512,
            kex::DH_G18_SHA512,
            kex::ECDH_SHA2_NISTP256,
        ] {
            let only = Preferred {
                kex: vec![kex].into(),
                ..Preferred::DEFAULT
            };
            let session = connect_to(Sftp::Works, only)
                .await
                .unwrap_or_else(|err| panic!("{}: {err}", kex.as_ref()));
            assert!(session.weak_algorithms().is_empty(), "{}", kex.as_ref());
        }
        for mac in [mac::HMAC_SHA1, mac::HMAC_SHA1_ETM] {
            let only = Preferred {
                // ChaCha20 and GCM need no separate MAC.
                cipher: vec![cipher::AES_128_CTR].into(),
                mac: vec![mac].into(),
                ..Preferred::DEFAULT
            };
            let session = connect_to(Sftp::Works, only)
                .await
                .unwrap_or_else(|err| panic!("{}: {err}", mac.as_ref()));
            assert!(session.weak_algorithms().is_empty(), "{}", mac.as_ref());
        }
    }

    #[tokio::test]
    async fn a_server_without_any_usable_algorithm_is_an_error() {
        let none = Preferred {
            kex: vec![kex::NONE].into(),
            ..Preferred::DEFAULT
        };
        let err = connect_to(Sftp::Works, none)
            .await
            .expect_err("nothing in common");
        assert!(err.to_string().contains("No common"), "{err}");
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
