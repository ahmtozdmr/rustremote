//! Error types returned by `rustremote-crypto` operations.
//!
//! Error messages intentionally omit secret bytes, keys, and plaintext values.

use thiserror::Error;

/// Errors produced by cryptographic, KDF, and keyring operations.
#[derive(Debug, Error)]
pub enum CryptoError {
    /// Argon2id key derivation failed.
    #[error("key derivation failed: {0}")]
    Kdf(String),

    /// AES-256-GCM encryption failed.
    #[error("encryption failed")]
    Encryption,

    /// AES-256-GCM decryption failed due to a wrong key, wrong AAD, or tampered data.
    #[error("decryption failed: wrong key or tampered data")]
    Decryption,

    /// Provided key material did not match the expected byte length.
    #[error("invalid key length: expected {expected} bytes, got {actual}")]
    InvalidKeyLength {
        /// Required key length in bytes.
        expected: usize,
        /// Actual byte length supplied.
        actual: usize,
    },

    /// Encrypted blob structure or decoded UTF-8 payload was invalid.
    #[error("invalid encrypted blob: {0}")]
    InvalidBlob(&'static str),

    /// Encrypted blob carried an unsupported version byte.
    #[error("unsupported blob version: {0}")]
    UnsupportedVersion(u8),

    /// OS keyring or in-memory keyring operation failed.
    #[error("keyring error: {0}")]
    Keyring(String),
}

/// Convenience result alias for `rustremote-crypto`.
pub type Result<T> = std::result::Result<T, CryptoError>;
