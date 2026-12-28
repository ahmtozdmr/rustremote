//! Encryption, key derivation, and secret management for RustRemote.
//!
//! Modules:
//! - [`error`]: crate-level error enum without secret material
//! - [`secret`]: `zeroize`-backed [`SecretString`] and [`MasterKey`] wrappers
//! - [`kdf`]: Argon2id key derivation ([`KdfParams`], [`derive_master_key`])
//! - [`cipher`]: AES-256-GCM authenticated encryption and key-verifier helpers
//! - [`keyring`]: [`KeyringStore`] trait, Windows Credential Manager backend, and [`MemoryKeyring`]

pub mod cipher;
pub mod error;
pub mod kdf;
pub mod keyring;
pub mod secret;

pub use cipher::{
    blind_index, create_key_verifier, create_sealed_verifier, decrypt, encrypt, is_sealed_verifier,
    verify_key,
};
pub use error::CryptoError;
pub use kdf::{derive_master_key, KdfParams};
pub use keyring::{KeyringStore, MemoryKeyring};
pub use secret::{MasterKey, SecretString};
