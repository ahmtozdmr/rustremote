//! Error types returned by `rustremote-importer` operations.
//!
//! Error messages intentionally omit passwords, ciphertexts, and decrypted XML.

use rustremote_core::CoreError;
use thiserror::Error;

/// Errors produced while parsing or decrypting external connection files.
#[derive(Debug, Error)]
pub enum ImportError {
    /// XML parsing failed.
    #[error("xml parse error: {0}")]
    Xml(String),

    /// Document root element is not an mRemoteNG `Connections` element.
    #[error("not a valid mRemoteNG confCons.xml document")]
    NotConfCons,

    /// File uses an encryption engine or block cipher mode we do not support.
    #[error("unsupported cipher configuration: {0}")]
    UnsupportedCipher(String),

    /// Supplied import password failed the file's `Protected` check or full-file decryption.
    #[error("wrong import password")]
    WrongPassword,

    /// Legacy ciphertext decryption, decoding, or padding verification failed.
    #[error("failed to decrypt value")]
    Decrypt,

    /// CSV structure problem (missing column, broken quoting, empty file).
    #[error("csv error: {0}")]
    Csv(String),

    /// Tree construction failed while applying imported nodes.
    #[error("core tree error: {0}")]
    Core(#[from] CoreError),
}
