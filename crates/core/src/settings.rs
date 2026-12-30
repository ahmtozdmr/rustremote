//! Inheritable connection settings and their resolved concrete values.

use serde::{Deserialize, Serialize};

use crate::health::HealthCheckConfig;
use crate::id::NodeId;
use crate::inherit::Inheritable;
use crate::protocol::{
    Protocol, RdpMode, RdpResolution, SftpAccess, SftpLayout, SshAlgorithms, SshAuthMethod,
    WebEngine,
};
use crate::serial::SerialLine;

/// Opaque reference to a credential stored in `rustremote-storage` / OS Keyring.
///
/// `rustremote-core` never holds plaintext passwords or private key material.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CredentialRef(pub String);

/// Automatic reconnection policy for dropped sessions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReconnectPolicy {
    /// Whether auto-reconnect is active.
    pub enabled: bool,
    /// Maximum number of retry attempts before giving up.
    pub max_attempts: u32,
    /// Initial backoff delay in milliseconds.
    pub initial_delay_ms: u32,
    /// Upper bound for backoff delay in milliseconds.
    pub max_delay_ms: u32,
}

impl Default for ReconnectPolicy {
    fn default() -> Self {
        Self {
            enabled: true,
            max_attempts: 5,
            initial_delay_ms: 1000,
            max_delay_ms: 30000,
        }
    }
}

/// Sparse inheritable settings attached to tree defaults, folders, and connections.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Connection protocol.
    pub protocol: Inheritable<Protocol>,
    /// Login username (`None` means prompt or use system default).
    pub username: Inheritable<Option<String>>,
    /// Windows / directory domain, primarily for RDP.
    pub domain: Inheritable<Option<String>>,
    /// Opaque reference to stored password or secret material.
    pub credential: Inheritable<Option<CredentialRef>>,
    /// SSH/SFTP authentication strategy.
    pub ssh_auth: Inheritable<SshAuthMethod>,
    /// Automatically open an SFTP channel when an SSH session connects.
    pub auto_open_sftp: Inheritable<bool>,
    /// Whether SFTP is offered on SSH tabs.
    pub sftp_access: Inheritable<SftpAccess>,
    /// Preferred layout for the embedded SFTP manager.
    pub sftp_layout: Inheritable<SftpLayout>,
    /// Auto-reconnect configuration.
    pub reconnect: Inheritable<ReconnectPolicy>,
    /// RDP engine mode (Mode A embedded vs. Mode B external wrapper).
    pub rdp_mode: Inheritable<RdpMode>,
    /// RDP display resolution.
    pub rdp_resolution: Inheritable<RdpResolution>,
    /// Turn off NLA (CredSSP) for embedded RDP and use plain TLS security.
    pub rdp_no_nla: Inheritable<bool>,
    /// Do not play the sound of the remote computer in embedded RDP.
    pub rdp_no_sound: Inheritable<bool>,
    /// Do not share the clipboard with the remote computer in embedded RDP.
    pub rdp_no_clipboard: Inheritable<bool>,
    /// Whether VNC sessions connect in view-only mode.
    pub vnc_view_only: Inheritable<bool>,
    /// Do not share the clipboard with VNC servers.
    pub vnc_no_clipboard: Inheritable<bool>,
    /// Hosting engine for Web connections.
    pub web_engine: Inheritable<WebEngine>,
    /// Allow self-signed / invalid TLS certificates for WebView2 tabs.
    pub web_ignore_cert_errors: Inheritable<bool>,
    /// Fill and submit the login form of embedded Web tabs with the stored credentials.
    pub web_auto_login: Inheritable<bool>,
    /// Management page of an SSH host, see [`crate::management`]; `None` = it has none.
    pub management: Inheritable<Option<String>>,
    /// What kind of device it is, see [`crate::device_kind`]; decides which tools are offered.
    pub device_kind: Inheritable<Option<String>>,
    /// SSH host the connection goes through, see [`crate::jump`]; `None` = directly.
    #[serde(skip_serializing_if = "Inheritable::is_inherit")]
    pub jump: Inheritable<Option<NodeId>>,
    /// Whether outdated SSH algorithms may be used.
    #[serde(skip_serializing_if = "Inheritable::is_inherit")]
    pub ssh_algorithms: Inheritable<SshAlgorithms>,
    /// Speed and format of a serial port.
    pub serial_line: Inheritable<SerialLine>,
    /// Tab panel (group) name; `None` leaves the tab ungrouped.
    pub panel: Inheritable<Option<String>>,
    /// Colour mark from [`crate::colors::COLORS`]; `None` = no colour.
    pub color: Inheritable<Option<String>>,
    /// Periodic health-check configuration.
    pub health_check: Inheritable<HealthCheckConfig>,
}

/// Concrete settings produced after walking defaults -> ancestors -> node.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ResolvedSettings {
    /// Effective connection protocol.
    pub protocol: Protocol,
    /// Effective login username.
    pub username: Option<String>,
    /// Effective domain.
    pub domain: Option<String>,
    /// Effective credential reference.
    pub credential: Option<CredentialRef>,
    /// Effective SSH/SFTP authentication method.
    pub ssh_auth: SshAuthMethod,
    /// Effective automatic SFTP setting.
    pub auto_open_sftp: bool,
    /// Effective SFTP availability choice.
    pub sftp_access: SftpAccess,
    /// Effective SFTP UI layout.
    pub sftp_layout: SftpLayout,
    /// Effective auto-reconnect policy.
    pub reconnect: ReconnectPolicy,
    /// Effective RDP mode.
    pub rdp_mode: RdpMode,
    /// Effective RDP resolution.
    pub rdp_resolution: RdpResolution,
    /// Effective "NLA off" flag (default: NLA/CredSSP on).
    pub rdp_no_nla: bool,
    /// Effective "sound off" flag (default: sound on).
    pub rdp_no_sound: bool,
    /// Effective "clipboard off" flag (default: shared).
    pub rdp_no_clipboard: bool,
    /// Effective VNC view-only flag.
    pub vnc_view_only: bool,
    /// Effective "clipboard off" flag of VNC (default: shared).
    pub vnc_no_clipboard: bool,
    /// Effective Web hosting engine.
    pub web_engine: WebEngine,
    /// Effective per-tab self-signed SSL bypass flag.
    pub web_ignore_cert_errors: bool,
    /// Effective Web auto-login flag.
    pub web_auto_login: bool,
    /// Effective management page.
    pub management: Option<String>,
    /// Effective kind of device; `None` = nobody said.
    pub device_kind: Option<String>,
    /// Effective jump server; the host itself counts as none, see [`crate::jump`].
    pub jump: Option<NodeId>,
    /// Effective choice about outdated SSH algorithms.
    pub ssh_algorithms: SshAlgorithms,
    /// Effective speed and format of a serial port.
    pub serial_line: SerialLine,
    /// Effective tab panel name.
    pub panel: Option<String>,
    /// Effective colour mark.
    pub color: Option<String>,
    /// Effective health-check configuration.
    pub health_check: HealthCheckConfig,
}

impl ResolvedSettings {
    /// Overlay all explicitly set fields from `layer` onto `self`.
    pub fn apply(&mut self, layer: &Settings) {
        layer.protocol.apply_to(&mut self.protocol);
        layer.username.apply_to(&mut self.username);
        layer.domain.apply_to(&mut self.domain);
        layer.credential.apply_to(&mut self.credential);
        layer.ssh_auth.apply_to(&mut self.ssh_auth);
        layer.auto_open_sftp.apply_to(&mut self.auto_open_sftp);
        layer.sftp_access.apply_to(&mut self.sftp_access);
        layer.sftp_layout.apply_to(&mut self.sftp_layout);
        layer.reconnect.apply_to(&mut self.reconnect);
        layer.rdp_mode.apply_to(&mut self.rdp_mode);
        layer.rdp_resolution.apply_to(&mut self.rdp_resolution);
        layer.rdp_no_nla.apply_to(&mut self.rdp_no_nla);
        layer.rdp_no_sound.apply_to(&mut self.rdp_no_sound);
        layer.rdp_no_clipboard.apply_to(&mut self.rdp_no_clipboard);
        layer.vnc_view_only.apply_to(&mut self.vnc_view_only);
        layer.vnc_no_clipboard.apply_to(&mut self.vnc_no_clipboard);
        layer.web_engine.apply_to(&mut self.web_engine);
        layer
            .web_ignore_cert_errors
            .apply_to(&mut self.web_ignore_cert_errors);
        layer.web_auto_login.apply_to(&mut self.web_auto_login);
        layer.management.apply_to(&mut self.management);
        layer.device_kind.apply_to(&mut self.device_kind);
        layer.jump.apply_to(&mut self.jump);
        layer.ssh_algorithms.apply_to(&mut self.ssh_algorithms);
        layer.serial_line.apply_to(&mut self.serial_line);
        layer.panel.apply_to(&mut self.panel);
        layer.color.apply_to(&mut self.color);
        layer.health_check.apply_to(&mut self.health_check);
    }
}

#[cfg(test)]
mod tests {
    use super::Settings;

    #[test]
    fn empty_json_deserializes_to_all_inherit() {
        let settings: Settings = serde_json::from_str("{}").expect("valid empty settings JSON");
        assert_eq!(settings, Settings::default());
        assert!(settings.protocol.is_inherit());
        assert!(settings.auto_open_sftp.is_inherit());
        assert!(settings.username.is_inherit());
        assert!(settings.panel.is_inherit());
        assert!(settings.color.is_inherit());
        assert!(settings.management.is_inherit());
        assert!(settings.device_kind.is_inherit());
        assert!(settings.jump.is_inherit());
        // Files of hosts without one stay as older versions know them.
        let written = serde_json::to_string(&settings).unwrap();
        assert!(!written.contains("jump") && !written.contains("ssh_algorithms"));
    }
}
