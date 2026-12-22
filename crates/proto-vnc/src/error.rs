//! Error types returned by `rustremote-proto-vnc` operations.
//!
//! Error messages intentionally omit VNC passwords.

use thiserror::Error;

/// Errors produced by embedded VNC client sessions.
#[derive(Debug, Error)]
pub enum ProtoVncError {
    /// Underlying TCP or I/O error.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    /// VNC protocol, handshake, or authentication error.
    #[error("vnc protocol error: {0}")]
    Protocol(String),

    /// Invalid caller-supplied configuration.
    #[error("invalid configuration: {0}")]
    InvalidConfig(&'static str),

    /// Session event or input channel closed unexpectedly.
    #[error("channel closed")]
    ChannelClosed,

    /// Network connection exceeded the configured timeout.
    #[error("operation timed out")]
    Timeout,

    /// Interactive input was blocked because the session is configured as view-only.
    #[error("session is view-only")]
    ViewOnly,
}

/// Convenience result alias for `rustremote-proto-vnc`.
pub type Result<T> = std::result::Result<T, ProtoVncError>;
