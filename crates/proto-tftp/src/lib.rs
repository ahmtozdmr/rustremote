//! Temporary TFTP server (RFC 1350) for handing one device a file, such as
//! new firmware.
//!
//! TFTP has no login and no encryption. What the server gives away is therefore
//! limited from the start: the files directly in one folder, to one address,
//! until a set time, and nothing can be written.

mod folder;
mod packet;
mod server;
mod transfer;

pub use folder::{files_in, find_file, FileInfo};
pub use server::{Config, Event, Server, Stop, MAX_LIFETIME};
pub use transfer::Failure;

use thiserror::Error;

/// Port devices send their requests to.
pub const TFTP_PORT: u16 = 69;

/// Why the server cannot start.
#[derive(Debug, Error)]
pub enum TftpError {
    /// Another program, probably another TFTP server, uses the port.
    #[error("port {0} is already in use")]
    PortInUse(u16),
    /// The system does not let this program use the port (Linux, ports below 1024).
    #[error("no permission for port {0}")]
    PortDenied(u16),
    /// There is no way to the device.
    #[error("no network connection to {0}")]
    NoRoute(std::net::IpAddr),
    /// The folder cannot be read.
    #[error("the folder cannot be read: {0}")]
    Folder(std::io::Error),
    /// Anything else the system reports.
    #[error(transparent)]
    Io(std::io::Error),
}
