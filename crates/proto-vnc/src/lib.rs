//! Embedded VNC client backed by `vnc-rs` for RustRemote.

pub mod client;
mod clipboard;
pub mod config;
pub mod error;
mod frames;
mod login;

pub use client::{VncClientEvent, VncInput, VncRect, VncSession};
pub use config::VncConnectConfig;
pub use error::{ProtoVncError, Result};
