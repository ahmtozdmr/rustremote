//! Persistent SQLite storage (`rusqlite` bundled), schema migrations,
//! and encrypted credential vault for RustRemote.
//!
//! `rusqlite` operations are synchronous; the Tauri layer must invoke them
//! inside `tokio::task::spawn_blocking` (or a dedicated DB thread).

pub mod backup;
mod cover;
pub mod deleted_nodes;
pub mod device_configs;
pub mod device_readings;
pub mod error;
pub mod hello;
mod locked_key;
pub mod migrations;
pub mod seal;
mod stored;
pub mod vault;

pub use error::StorageError;
pub use vault::Vault;
