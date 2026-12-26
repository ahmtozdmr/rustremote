//! Error types returned by `rustremote-proto-rdp` operations.
//!
//! Error messages intentionally omit passwords and secret credentials.

use thiserror::Error;

/// Errors produced by embedded (Mode A) and external (Mode B) RDP engines.
#[derive(Debug, Error)]
pub enum ProtoRdpError {
    /// Underlying filesystem, process, or socket I/O error.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    /// RDP connection sequence or authentication error.
    #[error("rdp connector error: {0}")]
    Connector(String),

    /// Active RDP session error.
    #[error("rdp session error: {0}")]
    Session(String),

    /// TLS upgrade or certificate validation error.
    #[error("rdp tls error: {0}")]
    Tls(String),

    /// No trusted authority vouches for the server's certificate, and it is not
    /// the one accepted before. Nothing but the TLS handshake was exchanged.
    #[error("rdp server certificate is not trusted ({fingerprint})")]
    CertificateRejected {
        /// SHA-256 fingerprint of the certificate.
        fingerprint: String,
    },

    /// The server dropped or refused the TLS handshake itself, typically an old
    /// Windows (7 / Server 2008 R2 / 2012) without a TLS version we support.
    #[error("rdp tls handshake refused: {0}")]
    TlsHandshakeRefused(String),

    /// The server only offers Standard RDP Security (no TLS, no NLA), which the
    /// embedded client does not speak. Typical for old or specially configured
    /// Windows servers.
    #[error("rdp server only supports Standard RDP Security: {0}")]
    StandardSecurityOnly(String),

    /// Invalid caller-supplied configuration.
    #[error("invalid configuration: {0}")]
    InvalidConfig(&'static str),

    /// Requested RDP mode is not supported in this context.
    #[error("unsupported rdp mode: {0}")]
    UnsupportedMode(&'static str),

    /// Spawning an external RDP client process failed.
    #[error("failed to launch {program}: {reason}")]
    ProcessSpawn {
        /// External binary name or path.
        program: String,
        /// Spawn failure description.
        reason: String,
    },

    /// The Windows RDP control (`mstscax.dll`) could not be created or set up.
    #[error("windows rdp control: {0}")]
    NativeControl(String),

    /// Session event or input channel closed unexpectedly.
    #[error("channel closed")]
    ChannelClosed,

    /// Network connection exceeded the configured timeout.
    #[error("operation timed out")]
    Timeout,
}

/// Convenience result alias for `rustremote-proto-rdp`.
pub type Result<T> = std::result::Result<T, ProtoRdpError>;
