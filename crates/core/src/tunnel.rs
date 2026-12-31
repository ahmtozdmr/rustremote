//! Port forwarding: one port that only an SSH server can reach, opened on this
//! computer.
//!
//! The server is stored as a reference to a saved host, so no login is in here.

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

use crate::address::broken_ip;
use crate::NodeId;

/// Longest accepted name, in characters.
const MAX_NAME: usize = 80;
/// Longest host name DNS knows.
const MAX_HOST: usize = 253;
/// Most tunnels that are stored.
pub const MAX_TUNNELS: usize = 200;

/// A stored port forwarding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tunnel {
    /// Unique identifier.
    pub id: Uuid,
    /// Name given by the user, may be empty.
    #[serde(default)]
    pub name: String,
    /// The saved SSH host the connection goes through.
    pub via: NodeId,
    /// Address as the SSH server sees it; `127.0.0.1` is the server itself.
    pub host: String,
    /// Port at that address.
    pub port: u16,
    /// Port on this computer.
    pub local_port: u16,
}

/// Why a tunnel cannot be stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum TunnelError {
    /// Not an IP address or host name.
    #[error("the target must be an IP address or a host name")]
    Host,
    /// Port 0.
    #[error("ports go from 1 to 65535")]
    Port,
    /// The name is too long or has control characters.
    #[error("the name cannot be used")]
    Name,
    /// The list is full.
    #[error("too many tunnels")]
    TooMany,
}

impl Tunnel {
    /// The tunnel with tidy texts.
    pub fn checked(self) -> Result<Self, TunnelError> {
        let name = self.name.trim();
        if name.chars().count() > MAX_NAME || name.chars().any(char::is_control) {
            return Err(TunnelError::Name);
        }
        let host = self.host.trim();
        // An IPv6 address as it is written in front of a port.
        let host = host
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
            .unwrap_or(host);
        let usable = |c: char| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ':' | '%');
        let ipv6 = host.contains(':');
        if host.is_empty()
            || host.len() > MAX_HOST
            || !host.chars().all(usable)
            || broken_ip(host)
            // `host:port` in the field for the host.
            || (ipv6 && host.split('%').next().is_none_or(|ip| ip.parse::<std::net::Ipv6Addr>().is_err()))
        {
            return Err(TunnelError::Host);
        }
        if self.port == 0 || self.local_port == 0 {
            return Err(TunnelError::Port);
        }
        Ok(Self {
            name: name.to_owned(),
            host: host.to_owned(),
            ..self
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tunnel(host: &str) -> Tunnel {
        Tunnel {
            id: Uuid::nil(),
            name: " db ".into(),
            via: NodeId::new(),
            host: host.into(),
            port: 5432,
            local_port: 15432,
        }
    }

    #[test]
    fn addresses_are_tidied_and_checked() {
        for (typed, kept) in [
            (" 10.0.0.5 ", "10.0.0.5"),
            ("db-01.example.com", "db-01.example.com"),
            ("[2001:db8::1]", "2001:db8::1"),
            ("fe80::1%eth0", "fe80::1%eth0"),
        ] {
            let checked = tunnel(typed).checked().unwrap();
            assert_eq!((checked.host.as_str(), checked.name.as_str()), (kept, "db"));
        }
        let long = "a".repeat(254);
        for typed in [
            "",
            "  ",
            "http://10.0.0.5",
            "10.0.0.5:5432",
            "10.8.0.298",
            "db 01",
            "db\n01",
            &long,
        ] {
            assert_eq!(tunnel(typed).checked(), Err(TunnelError::Host), "{typed}");
        }
    }

    #[test]
    fn ports_and_names_have_limits() {
        for (port, local_port) in [(0, 1), (1, 0)] {
            let bad = Tunnel {
                port,
                local_port,
                ..tunnel("db")
            };
            assert_eq!(bad.checked(), Err(TunnelError::Port));
        }
        for name in ["a\u{7}b".to_owned(), "a".repeat(81)] {
            let bad = Tunnel {
                name,
                ..tunnel("db")
            };
            assert_eq!(bad.checked(), Err(TunnelError::Name));
        }
    }
}
