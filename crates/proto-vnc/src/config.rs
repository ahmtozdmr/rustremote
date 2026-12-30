//! VNC connection configuration and validation helpers.

use std::fmt;
use std::net::SocketAddr;
use std::time::Duration;

use zeroize::Zeroizing;

use crate::error::{ProtoVncError, Result};

/// Configuration required to establish an embedded VNC session.
#[derive(Clone)]
pub struct VncConnectConfig {
    /// Hostname or IP address of the VNC server.
    pub host: String,
    /// VNC TCP port (normally `5900`).
    pub port: u16,
    /// Connect here instead: the end of a way through a jump server.
    pub dial: Option<SocketAddr>,
    /// Optional VNC password held in zeroizing memory (redacted in `Debug`).
    pub password: Option<Zeroizing<String>>,
    /// Block outgoing keyboard, pointer, and clipboard events when `true`.
    pub view_only: bool,
    /// Share the clipboard. View-only sessions receive texts but send none.
    pub clipboard: bool,
    /// Allow sharing the desktop with other concurrent VNC clients.
    pub allow_shared: bool,
    /// TCP connection timeout.
    pub connect_timeout: Duration,
}

impl fmt::Debug for VncConnectConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VncConnectConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("dial", &self.dial)
            .field("password", &self.password.as_ref().map(|_| "***"))
            .field("view_only", &self.view_only)
            .field("clipboard", &self.clipboard)
            .field("allow_shared", &self.allow_shared)
            .field("connect_timeout", &self.connect_timeout)
            .finish()
    }
}

impl VncConnectConfig {
    /// Validate required connection parameters before opening a TCP socket.
    pub fn validate(&self) -> Result<()> {
        if self.host.trim().is_empty() {
            return Err(ProtoVncError::InvalidConfig("host must not be empty"));
        }
        if self.port == 0 {
            return Err(ProtoVncError::InvalidConfig("port must be greater than 0"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::VncConnectConfig;
    use std::time::Duration;
    use zeroize::Zeroizing;

    #[test]
    fn debug_redacts_password_and_validate_checks_host_port() {
        let mut cfg = VncConnectConfig {
            host: "vnc.local".into(),
            port: 5900,
            dial: None,
            password: Some(Zeroizing::new("vnc-secret-pw".into())),
            view_only: false,
            clipboard: true,
            allow_shared: true,
            connect_timeout: Duration::from_secs(10),
        };
        let dbg = format!("{cfg:?}");
        assert!(!dbg.contains("vnc-secret-pw"));
        assert!(dbg.contains("***"));
        assert!(cfg.validate().is_ok());

        cfg.host = "".into();
        assert!(cfg.validate().is_err());

        cfg.host = "vnc.local".into();
        cfg.port = 0;
        assert!(cfg.validate().is_err());
    }
}
