//! Error types returned by `rustremote-storage` operations.

use thiserror::Error;

/// Errors produced by SQLite migrations, vault locking, and repository queries.
#[derive(Debug, Error)]
pub enum StorageError {
    /// Underlying SQLite error.
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    /// JSON serialization or deserialization failed.
    #[error("serialization error: {0}")]
    Serde(#[from] serde_json::Error),

    /// Cryptographic or key-derivation failure.
    #[error("crypto error: {0}")]
    Crypto(#[from] rustremote_crypto::CryptoError),

    /// Tree invariant violation while rebuilding persisted nodes.
    #[error("core tree error: {0}")]
    Core(#[from] rustremote_core::CoreError),

    /// Vault has not been initialized with a master password yet.
    #[error("vault is not initialized")]
    NotInitialized,

    /// Vault was already initialized.
    #[error("vault is already initialized")]
    AlreadyInitialized,

    /// Operation requires an unlocked vault.
    #[error("vault is locked")]
    Locked,

    /// Device passwords are not kept in a vault without a master password.
    #[error("a master password is required for device passwords")]
    MasterPasswordRequired,

    /// The key of a team member is not kept in a vault without a master password.
    #[error("a master password is required for the team key")]
    TeamKeyNeedsPassword,

    /// Windows Hello protects nothing in a vault whose key is in the program.
    #[error("a master password is required for Windows Hello")]
    HelloNeedsPassword,

    /// Windows Hello is not turned on, or wants the master password first.
    #[error("Windows Hello cannot open the vault now")]
    HelloNotReady,

    /// The key of Windows Hello does not fit this vault any more.
    #[error("Windows Hello does not fit this vault any more")]
    HelloBroken,

    /// Supplied master password or master key failed verification.
    #[error("wrong master password or key")]
    WrongPassword,

    /// Persisted row contained malformed or unexpected data.
    #[error("invalid stored data: {0}")]
    InvalidData(String),

    /// Database schema version is newer than this binary supports.
    #[error("unsupported database schema version: {0}")]
    UnsupportedSchema(i64),
}

/// Convenience result alias for `rustremote-storage`.
pub type Result<T> = std::result::Result<T, StorageError>;
