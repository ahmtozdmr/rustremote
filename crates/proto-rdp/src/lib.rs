//! Hybrid RDP engine for RustRemote:
//! - **Mode A**: Embedded pure-Rust client (`IronRDP` + `rustls-ring`).
//! - **Mode B**: Native Windows / external client wrapper (`mstsc.exe`).
//! - **Mode C**: The Windows RDP control (`mstscax.dll`) hosted in a tab ([`mstscax`]).
//!   It needs a window on the UI thread, so the app drives it directly.

mod audio;
mod clipboard;
pub mod config;
mod credential;
pub mod embedded;
pub mod error;
pub mod exceptions;
pub mod external;
mod handshake;
pub mod mstscax;
mod outbound;
mod problem;
mod relay;
#[cfg(windows)]
mod system;

pub use clipboard::{FileTransfer, TransferDirection, TransferState};
pub use config::{CertificateCheck, RdpConnectConfig};
pub use credential::{forget_logins, remove_left_logins};
pub use embedded::{
    look_at_certificate, EmbeddedRdpSession, Looked, RdpEvent, RdpFrameUpdate, RdpInput,
    RdpMouseButton, SessionEnd,
};
pub use error::{ProtoRdpError, Result};
pub use external::{build_mstsc_args, launch_mstsc, ExternalRdpSession};
pub use problem::DisconnectKind;
pub use relay::RemoteFiles;
#[cfg(windows)]
pub use system::{explorer, system_program};

use rustremote_core::protocol::RdpMode;
use tokio::sync::mpsc;

/// Unified handle representing either a Mode A embedded or Mode B external RDP session.
#[derive(Debug)]
pub enum RdpSession {
    /// Embedded pure-Rust `IronRDP` session streaming frames to the UI.
    Embedded(EmbeddedRdpSession),
    /// External native client process (`mstsc.exe`).
    External(Box<ExternalRdpSession>),
}

/// Dispatch an RDP connection using the hybrid mode configured in `config.mode`.
pub async fn connect_hybrid(
    config: RdpConnectConfig,
    viewport_width: u16,
    viewport_height: u16,
) -> Result<(RdpSession, Option<mpsc::Receiver<RdpEvent>>)> {
    match config.mode {
        // Mode C has no session object here; without its window the embedded client is used.
        RdpMode::Embedded | RdpMode::EmbeddedNative => {
            let (session, rx) =
                EmbeddedRdpSession::connect(config, viewport_width, viewport_height).await?;
            Ok((RdpSession::Embedded(session), Some(rx)))
        }
        RdpMode::ExternalMstsc => {
            let session = launch_mstsc(&config).await?;
            Ok((RdpSession::External(Box::new(session)), None))
        }
    }
}
