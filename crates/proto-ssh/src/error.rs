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

    /// Underlying session is no longer connected.
    #[error("session disconnected")]
    Disconnected,
}

/// Convenience result alias for `rustremote-proto-ssh`.
pub type Result<T> = std::result::Result<T, ProtoSshError>;
