//! Error types returned by `rustremote-proto-ssh` operations.
//!
//! Error messages intentionally omit passwords, passphrases, and private key contents.

use thiserror::Error;

/// Errors produced by SSH, SFTP, and health-check operations.
#[derive(Debug, Error)]
pub enum ProtoSshError {
    /// Underlying network or filesystem I/O error.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    /// SSH transport or protocol error.
    #[error("ssh error: {0}")]
    Ssh(String),

    /// SFTP subsystem error.
    #[error("sftp error: {0}")]
    Sftp(String),

    /// A new remote file would take the name of an existing entry.
    #[error("a file or folder with this name already exists")]
    AlreadyExists,

    /// The server does not let this user write in the remote folder.
    #[error("permission denied by the server")]
    PermissionDenied,

    /// The file is over the limit of the text editor.
    #[error("the file is too large to edit (at most 2 MB)")]
    FileTooLarge,

    /// The file holds NUL bytes or is not UTF-8.
    #[error("not a UTF-8 text file")]
    BinaryFile,

    /// The path is a folder, a pipe or a device.
    #[error("not a regular file")]
    NotAFile,

    /// The remote file is gone.
    #[error("the file does not exist on the server")]
    FileMissing,

    /// The server does not let this user read the file.
    #[error("permission denied while reading the file")]
    FileReadDenied,

    /// The server does not let this user write the file.
    #[error("permission denied while writing the file")]
    FileWriteDenied,

    /// The file on the server is not the one that was opened any more.
    #[error("the file was changed on the server in the meantime")]
    FileModified,

    /// Writing stopped after the old content was cut off.
    #[error("the file was not written completely: {0}")]
    FileIncomplete(String),

    /// The partly sent file is not as it was left: it has to be sent from the start.
    #[error("the partly sent file was changed on the server")]
    PartChanged,

    /// Source and target of a copy between servers are one file.
    #[error("source and target are the same file")]
    CopySameFile,

    /// The connection to the server that is copied from was lost.
    #[error("the connection to the source server was lost")]
    CopySourceLost,

    /// The connection to the server that is copied to was lost.
    #[error("the connection to the target server was lost")]
    CopyTargetLost,

    /// The target server does not let this user write the file or its folder.
    #[error("permission denied at the target server")]
    CopyDenied,

    /// Reading at the source of a copy between servers failed.
    #[error("{0}")]
    CopyRead(String),

    /// Writing at the target of a copy between servers failed.
    #[error("{0}")]
    CopyWrite(String),

    /// A folder with something in it is never deleted.
    #[error("the folder is not empty")]
    FolderNotEmpty,

    /// The server does not know a user of this name.
    #[error("no such user: {0}")]
    UnknownUser(String),

    /// The server does not know a group of this name.
    #[error("no such group: {0}")]
    UnknownGroup(String),

    /// The permissions of a system folder are never changed with all its content.
    #[error("not for a system folder with everything in it")]
    SystemFolder,

    /// More files than one change is made for.
    #[error("too many files")]
    TooManyFiles,

    /// `sudo` asks for a password and none was given.
    #[error("sudo asks for a password")]
    SudoPasswordNeeded,

    /// `sudo` did not accept the password.
    #[error("sudo rejected the password")]
    SudoWrongPassword,

    /// `sudo` or the command it runs failed; the file was not touched.
    #[error("{0}")]
    Sudo(String),

    /// Docker did not do what it was asked.
    #[error(transparent)]
    Docker(#[from] crate::docker::DockerError),
    /// A service or the journal could not be used as asked.
    #[error(transparent)]
    Service(#[from] crate::services::ServiceError),

    /// Not usable as the name of a single remote file.
    #[error("invalid file name")]
    InvalidFileName,

    /// Authentication was rejected or key loading failed.
    #[error("authentication failed: {0}")]
    AuthFailed(&'static str),

    /// Remote host key did not match the pinned SHA-256 fingerprint.
    #[error("host key rejected for {host}: {fingerprint}")]
    HostKeyRejected {
        /// Target hostname or IP address.
        host: String,
        /// Presented SHA-256 fingerprint.
        fingerprint: String,
    },

    /// Invalid caller-supplied configuration.
    #[error("invalid configuration: {0}")]
    InvalidConfig(&'static str),

    /// Remote or local channel closed unexpectedly.
    #[error("channel closed")]
    ChannelClosed,

    /// Network operation exceeded its configured timeout.
    #[error("operation timed out")]
    Timeout,

    /// The user stopped a file transfer.
    #[error("transfer cancelled")]
    Cancelled,

    /// The person did not answer a question of the server.
    #[error("login cancelled")]
    LoginCancelled,

    /// The server hung up while it was waiting for an answer.
    #[error("the server closed the connection while waiting for an answer")]
    LoginExpired,

    /// The server hung up before any login was sent: too many sessions, an
    /// access list, or a way to connect it does not know.
    #[error("the server closed the connection before the login: {0}")]
    ClosedBeforeLogin(String),

    /// The server offers nothing up to date for a part of the connection, and
    /// outdated algorithms are not allowed. Holds what it would have been.
    #[error("the server offers only outdated algorithms: {0}")]
    OnlyOutdated(String),

    /// No SSH agent runs on this computer.
    #[error("no SSH agent is running")]
    AgentUnavailable,

    /// The agent holds no key this program can use.
    #[error("the SSH agent holds no usable key")]
    AgentNoKeys,

    /// The server knows a key, but the agent did not sign with it: the person
    /// declined, or did not touch the hardware key in time.
    #[error("the SSH agent did not sign with the key")]
    AgentRefused,

    /// The server knows none of the keys.
    #[error("the server accepted none of the {0} keys of the SSH agent")]
    AgentKeysRejected(usize),

    /// The server closed the connection while keys were offered; most allow
    /// only a few attempts.
    #[error("the server closed the connection after {0} keys of the SSH agent")]
    AgentHungUp(usize),

    /// Another program uses the port on this computer.
    #[error("port {0} is already in use on this computer")]
    PortInUse(u16),

    /// The system does not let this program use the port.
    #[error("the system does not allow port {0}")]
    PortDenied(u16),

    /// The SSH server does not forward ports, or not to this address.
    #[error("the SSH server does not allow port forwarding to this address")]
    ForwardDenied,

    /// The SSH server got no connection to the address behind it.
    #[error("the SSH server could not connect to the address")]
    ForwardUnreachable,

    /// Underlying session is no longer connected.
    #[error("session disconnected")]
    Disconnected,
}

/// Convenience result alias for `rustremote-proto-ssh`.
pub type Result<T> = std::result::Result<T, ProtoSshError>;
