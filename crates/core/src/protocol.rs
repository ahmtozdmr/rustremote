//! Protocol identifiers and protocol-specific option enums.

use serde::{Deserialize, Serialize};

/// Supported connection protocols.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Protocol {
    /// SSH2 terminal session (may also multiplex SFTP over the same connection).
    #[default]
    Ssh,
    /// Standalone SFTP file-transfer session.
    Sftp,
    /// No longer offered or connected. Kept so that trees, backups and imports
    /// that contain it still load.
    Telnet,
    /// Remote Desktop Protocol session (embedded IronRDP or external wrapper).
    Rdp,
    /// Virtual Network Computing session (`vnc-rs`).
    Vnc,
    /// Web application opened inside WebView2 or external Chrome `--app=`.
    Web,
    /// Terminal on a serial (COM) port of this computer; the host is the port's name.
    Serial,
}

impl Protocol {
    /// Standard default TCP port for this protocol; 0 for a serial port.
    pub fn default_port(self) -> u16 {
        match self {
            Self::Ssh | Self::Sftp => 22,
            Self::Telnet => 23,
            Self::Rdp => 3389,
            Self::Vnc => 5900,
            Self::Web => 443,
            Self::Serial => 0,
        }
    }

    /// Whether the host is an address on the network, not a port of this computer.
    pub fn on_network(self) -> bool {
        self != Self::Serial
    }

    /// Returns `true` for protocols capable of carrying an SFTP subsystem.
    pub fn supports_sftp(self) -> bool {
        matches!(self, Self::Ssh | Self::Sftp)
    }
}

/// Authentication method used for SSH and SFTP connections.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SshAuthMethod {
    /// Password authentication backed by a credential reference.
    #[default]
    Password,
    /// Private key authentication pointing to a local key file path.
    PrivateKey {
        /// Path to the SSH private key file.
        path: String,
    },
    /// SSH agent authentication.
    Agent,
}

/// Whether an SSH host may be reached with outdated algorithms (CBC ciphers,
/// SHA-1) when it offers nothing newer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SshAlgorithms {
    /// As the app setting `modern_ssh_only` says.
    #[default]
    General,
    /// An exception for an old device.
    AllowOld,
    /// Never, whatever the app setting says.
    ModernOnly,
}

impl SshAlgorithms {
    /// Whether only modern ones may be used, with `general` as the app setting.
    pub fn modern_only(self, general: bool) -> bool {
        match self {
            Self::General => general,
            Self::AllowOld => false,
            Self::ModernOnly => true,
        }
    }
}

/// Whether an SSH host offers SFTP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SftpAccess {
    /// Ask the server after the shell is up.
    #[default]
    Auto,
    /// Offer SFTP without asking.
    On,
    /// Never offer SFTP and never open a second channel (strict devices).
    Off,
}

/// Default UI layout when SFTP opens alongside or instead of an SSH terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SftpLayout {
    /// Side panel next to the active SSH terminal.
    #[default]
    SidePanel,
    /// Bottom panel beneath the active SSH terminal.
    BottomPanel,
    /// Dedicated dual-pane tab (local + remote).
    FullTab,
}

/// RDP execution engine selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RdpMode {
    /// Mode A: embedded pure-Rust client (`IronRDP`).
    #[default]
    Embedded,
    /// Mode B: native Windows `mstsc.exe` wrapper.
    ///
    /// Older vaults may still store the removed FreeRDP mode
    /// (`external_free_rdp`); it is read as this external mode.
    #[serde(alias = "external_free_rdp")]
    ExternalMstsc,
    /// Mode C (Windows only): the system's RDP control (`mstscax.dll`) hosted
    /// inside a tab. Elsewhere it behaves like [`RdpMode::Embedded`].
    EmbeddedNative,
}

/// Display resolution preference for RDP sessions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RdpResolution {
    /// Dynamically fit the RDP canvas to the hosting tab or pane.
    #[default]
    FitToWindow,
    /// Open in full-screen mode.
    Fullscreen,
    /// Use a fixed pixel resolution.
    Fixed {
        /// Frame width in pixels.
        width: u16,
        /// Frame height in pixels.
        height: u16,
    },
}

/// Hosting mode for Web connections.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebEngine {
    /// Isolated WebView2 tab embedded inside RustRemote.
    #[default]
    EmbeddedWebView,
    /// External Google Chrome launched in `--app=` mode.
    ExternalChrome,
}

#[cfg(test)]
mod tests {
    use super::Protocol;

    #[test]
    fn default_ports_match_standards() {
        assert_eq!(Protocol::Ssh.default_port(), 22);
        assert_eq!(Protocol::Sftp.default_port(), 22);
        assert_eq!(Protocol::Telnet.default_port(), 23);
        assert_eq!(Protocol::Rdp.default_port(), 3389);
        assert_eq!(Protocol::Vnc.default_port(), 5900);
        assert_eq!(Protocol::Web.default_port(), 443);
    }

    #[test]
    fn only_ssh_and_sftp_support_sftp() {
        assert!(Protocol::Ssh.supports_sftp());
        assert!(Protocol::Sftp.supports_sftp());
        assert!(!Protocol::Telnet.supports_sftp());
        assert!(!Protocol::Rdp.supports_sftp());
        assert!(!Protocol::Vnc.supports_sftp());
        assert!(!Protocol::Web.supports_sftp());
    }

    #[test]
    fn native_embedded_mode_has_a_stable_name_and_old_names_still_load() {
        use super::RdpMode;
        assert_eq!(
            serde_json::to_string(&RdpMode::EmbeddedNative).unwrap(),
            "\"embedded_native\""
        );
        for (stored, mode) in [
            ("embedded", RdpMode::Embedded),
            ("external_mstsc", RdpMode::ExternalMstsc),
            ("embedded_native", RdpMode::EmbeddedNative),
        ] {
            let json = format!("\"{stored}\"");
            assert_eq!(serde_json::from_str::<RdpMode>(&json).unwrap(), mode);
        }
        assert_eq!(RdpMode::default(), RdpMode::Embedded);
    }

    #[test]
    fn removed_freerdp_mode_still_loads_as_external_mstsc() {
        use super::RdpMode;
        let mode: RdpMode = serde_json::from_str("\"external_free_rdp\"").unwrap();
        assert_eq!(mode, RdpMode::ExternalMstsc);
        assert_eq!(
            serde_json::to_string(&RdpMode::ExternalMstsc).unwrap(),
            "\"external_mstsc\""
        );

        // The same inside a stored settings layer.
        let settings = crate::Settings {
            rdp_mode: crate::Inheritable::Value(RdpMode::ExternalMstsc),
            ..crate::Settings::default()
        };
        let legacy = serde_json::to_string(&settings)
            .unwrap()
            .replace("external_mstsc", "external_free_rdp");
        let loaded: crate::Settings = serde_json::from_str(&legacy).unwrap();
        assert_eq!(
            loaded.rdp_mode,
            crate::Inheritable::Value(RdpMode::ExternalMstsc)
        );
    }
}
