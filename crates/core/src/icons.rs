//! Built-in device/system icon names shared by the tree, editor and importers.

use crate::protocol::Protocol;

/// Every icon name the UI knows how to draw.
pub const ICONS: &[&str] = &[
    // OS / virtualization
    "linux",
    "windows",
    "debian",
    "ubuntu",
    "vmware",
    "proxmox",
    "nutanix",
    "docker",
    // Network / security
    "switch",
    "router",
    "firewall",
    "fortigate",
    "f5",
    "vpn",
    "wifi",
    // Hardware / management
    "server",
    "dell",
    "idrac",
    "hpe",
    "ilo",
    "storage",
    "nas",
    // General / protocol
    "web",
    "ssh",
    "rdp",
    "vnc",
    "sftp",
    "serial",
    "database",
    "folder",
];

/// Default icon used when a connection has no explicit icon.
pub fn default_icon_for(protocol: Protocol) -> &'static str {
    match protocol {
        Protocol::Ssh | Protocol::Telnet => "ssh",
        Protocol::Sftp => "sftp",
        Protocol::Rdp => "rdp",
        Protocol::Vnc => "vnc",
        Protocol::Web => "web",
        Protocol::Serial => "serial",
    }
}

/// Normalise a user supplied icon name: trims, lowercases and returns `None`
/// for empty or unknown names.
pub fn normalize_icon(raw: &str) -> Option<String> {
    let name = raw.trim().to_ascii_lowercase();
    ICONS.contains(&name.as_str()).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_known_icons() {
        for p in [
            Protocol::Ssh,
            Protocol::Sftp,
            Protocol::Telnet,
            Protocol::Rdp,
            Protocol::Vnc,
            Protocol::Web,
        ] {
            assert!(ICONS.contains(&default_icon_for(p)));
        }
    }

    #[test]
    fn normalize_rejects_unknown() {
        assert_eq!(normalize_icon(" FortiGate "), Some("fortigate".into()));
        assert_eq!(normalize_icon(""), None);
        assert_eq!(normalize_icon("nope"), None);
    }
}
