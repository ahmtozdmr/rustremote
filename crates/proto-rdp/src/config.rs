//! RDP connection configuration and validation helpers.

use std::fmt;
use std::net::SocketAddr;
use std::time::Duration;

use rustremote_core::protocol::{RdpMode, RdpResolution};
use zeroize::Zeroizing;

use crate::error::{ProtoRdpError, Result};

/// How the embedded modes check the certificate of a server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CertificateCheck {
    /// Not at all.
    Off,
    /// It has to come from an authority this computer trusts and be made for the
    /// host, or have this SHA-256 fingerprint. The Windows control knows no
    /// fingerprint: there Windows asks and remembers the answer.
    On {
        /// Fingerprint the person has accepted before.
        accepted: Option<String>,
    },
}

/// Configuration required to establish an embedded or external RDP session.
#[derive(Clone)]
pub struct RdpConnectConfig {
    /// Hostname or IP address of the RDP server.
    pub host: String,
    /// RDP TCP port (normally `3389`).
    pub port: u16,
    /// Connect here instead: the end of a way through a jump server. Certificates
    /// and logins of the embedded client are still those of `host`.
    pub dial: Option<SocketAddr>,
    /// Login username.
    pub username: String,
    /// Login password held in zeroizing memory (redacted in `Debug`, never written to `.rdp` or CLI args).
    pub password: Zeroizing<String>,
    /// Optional Active Directory / Windows domain.
    pub domain: Option<String>,
    /// Execution mode (Mode A embedded `IronRDP` vs. Mode B external wrapper).
    pub mode: RdpMode,
    /// Preferred desktop resolution.
    pub resolution: RdpResolution,
    /// TCP connection timeout for embedded sessions.
    pub connect_timeout: Duration,
    /// Client machine name sent during RDP negotiation.
    pub client_name: String,
    /// Use NLA (CredSSP); when off, only TLS security is offered.
    pub nla: bool,
    /// Play the sound of the remote computer (embedded sessions).
    pub sound: bool,
    /// Share the clipboard with the remote computer (embedded modes).
    pub clipboard: bool,
    /// What the embedded modes do with the server's certificate.
    pub certificate: CertificateCheck,
}

impl fmt::Debug for RdpConnectConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RdpConnectConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("dial", &self.dial)
            .field("username", &self.username)
            .field("password", &"***")
            .field("domain", &self.domain)
            .field("mode", &self.mode)
            .field("resolution", &self.resolution)
            .field("connect_timeout", &self.connect_timeout)
            .field("client_name", &self.client_name)
            .field("sound", &self.sound)
            .field("clipboard", &self.clipboard)
            .finish()
    }
}

impl RdpConnectConfig {
    /// User name and domain for authentication: surrounding whitespace is
    /// trimmed and `DOMAIN\user` is split (an explicit domain wins). A UPN
    /// (`user@domain`) is passed through unchanged. `.\user`, an account of the
    /// server itself, wins over the domain: that may come from the folder.
    pub fn login(&self) -> (String, Option<String>) {
        let user = self.username.trim();
        let explicit = self
            .domain
            .as_deref()
            .map(str::trim)
            .filter(|d| !d.is_empty())
            .map(str::to_owned);
        match user.split_once('\\') {
            Some((domain, name)) if !name.trim().is_empty() => {
                let embedded = domain.trim();
                let domain = explicit
                    .filter(|_| embedded != ".")
                    .or_else(|| (!embedded.is_empty()).then(|| embedded.to_owned()));
                (name.trim().to_owned(), domain)
            }
            _ => (user.to_owned(), explicit),
        }
    }

    /// The address and port a connection goes to.
    pub fn endpoint(&self) -> (String, u16) {
        match self.dial {
            Some(dial) => (dial.ip().to_string(), dial.port()),
            None => (self.host.trim().to_owned(), self.port),
        }
    }

    /// Validate required connection parameters before opening a socket or spawning a client.
    pub fn validate(&self) -> Result<()> {
        if self.host.trim().is_empty() {
            return Err(ProtoRdpError::InvalidConfig("host must not be empty"));
        }
        if self.port == 0 {
            return Err(ProtoRdpError::InvalidConfig("port must be greater than 0"));
        }
        Ok(())
    }

    /// Resolve effective pixel dimensions for embedded rendering.
    pub fn dimensions(&self, fallback_width: u16, fallback_height: u16) -> (u16, u16) {
        match self.resolution {
            RdpResolution::Fixed { width, height } => (width, height),
            RdpResolution::FitToWindow | RdpResolution::Fullscreen => {
                (fallback_width, fallback_height)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CertificateCheck, RdpConnectConfig};
    use rustremote_core::protocol::{RdpMode, RdpResolution};
    use std::time::Duration;
    use zeroize::Zeroizing;

    fn sample_config() -> RdpConnectConfig {
        RdpConnectConfig {
            host: "win-01.local".into(),
            port: 3389,
            dial: None,
            username: "admin".into(),
            password: Zeroizing::new("super-secret-rdp-pw".into()),
            domain: Some("CORP".into()),
            mode: RdpMode::Embedded,
            resolution: RdpResolution::FitToWindow,
            connect_timeout: Duration::from_secs(10),
            client_name: "RustRemote".into(),
            nla: true,
            sound: true,
            clipboard: true,
            certificate: CertificateCheck::Off,
        }
    }

    #[test]
    fn debug_redacts_password() {
        let cfg = sample_config();
        let dbg = format!("{cfg:?}");
        assert!(!dbg.contains("super-secret-rdp-pw"));
        assert!(dbg.contains("***"));
    }

    #[test]
    fn validate_rejects_empty_host_and_zero_port() {
        let mut cfg = sample_config();
        assert!(cfg.validate().is_ok());

        cfg.host = "   ".into();
        assert!(cfg.validate().is_err());

        cfg = sample_config();
        cfg.port = 0;
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn dimensions_handles_all_resolution_variants() {
        let mut cfg = sample_config();
        cfg.resolution = RdpResolution::Fixed {
            width: 1920,
            height: 1080,
        };
        assert_eq!(cfg.dimensions(1280, 720), (1920, 1080));

        cfg.resolution = RdpResolution::FitToWindow;
        assert_eq!(cfg.dimensions(1280, 720), (1280, 720));

        cfg.resolution = RdpResolution::Fullscreen;
        assert_eq!(cfg.dimensions(1024, 768), (1024, 768));
    }

    #[test]
    fn login_trims_and_splits_domain_user() {
        let mut cfg = sample_config();
        cfg.username = "  CORP\\alice ".into();
        cfg.domain = None;
        assert_eq!(cfg.login(), ("alice".into(), Some("CORP".into())));
        cfg.domain = Some(" OTHER ".into());
        assert_eq!(cfg.login(), ("alice".into(), Some("OTHER".into())));
        cfg.username = ".\\alice".into();
        assert_eq!(cfg.login(), ("alice".into(), Some(".".into())));
        cfg.domain = None;
        assert_eq!(cfg.login(), ("alice".into(), Some(".".into())));
        cfg.username = "alice@corp.local".into();
        cfg.domain = Some(String::new());
        assert_eq!(cfg.login(), ("alice@corp.local".into(), None));
    }
}
