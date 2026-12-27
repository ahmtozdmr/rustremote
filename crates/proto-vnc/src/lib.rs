//! Embedded VNC client backed by `vnc-rs` for RustRemote.

pub mod client;
pub mod config;
pub mod error;
mod login;

pub use client::{VncClientEvent, VncInput, VncRect, VncSession};
pub use config::VncConnectConfig;
pub use error::{ProtoVncError, Result};
