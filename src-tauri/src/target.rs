//! Connection targets: saved tree nodes or ad-hoc Quick Connect endpoints,
//! resolved into everything a protocol needs (secrets included).

use rustremote_core::protocol::{RdpMode, RdpResolution, SftpAccess, SshAuthMethod, WebEngine};
use rustremote_core::{NodeKind, Protocol, ResolvedSettings};
use rustremote_storage::Vault;
use serde::Deserialize;
use zeroize::Zeroizing;

use crate::commands::tree::parse_id;
use crate::error::{AppError, AppResult};

/// What the UI asks to open.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TargetDto {
    /// A saved connection node.
    Node {
        /// Node id.
        id: String,
    },
    /// Quick Connect: not saved; inherits the tree defaults.
    Adhoc {
        /// Protocol.
        protocol: Protocol,
        /// Host or URL.
        host: String,
        /// Optional port.
        port: Option<u16>,
        /// Optional username.
        username: Option<String>,
        /// Optional password (never stored).
        password: Option<String>,
    },
}

/// Fully resolved endpoint.
pub struct Endpoint {
    /// Effective protocol.
    pub protocol: Protocol,
    /// Host or URL.
    pub host: String,
    /// Effective port.
    pub port: u16,
    /// Username, if any.
    pub username: Option<String>,
    /// Password / passphrase, if any.
    pub password: Option<Zeroizing<String>>,
    /// Windows domain.
    pub domain: Option<String>,
    /// SSH auth method.
    pub ssh_auth: SshAuthMethod,
    /// Whether SFTP is offered on SSH tabs.
    pub sftp_access: SftpAccess,
    /// RDP mode.
    pub rdp_mode: RdpMode,
    /// RDP resolution.
    pub rdp_resolution: RdpResolution,
    /// Embedded RDP without NLA/CredSSP.
    pub rdp_no_nla: bool,
    /// VNC view-only.
    pub vnc_view_only: bool,
    /// Web engine.
    pub web_engine: WebEngine,
    /// Accept invalid TLS certificates in web tabs.
    pub web_ignore_cert_errors: bool,
    /// Fill the login form of embedded web tabs.
    pub web_auto_login: bool,
}

fn from_resolved(
    resolved: ResolvedSettings,
    host: String,
    port: u16,
    password: Option<Zeroizing<String>>,
) -> Endpoint {
    Endpoint {
        protocol: resolved.protocol,
        host,
        port,
        username: resolved.username,
        password,
        domain: resolved.domain,
        ssh_auth: resolved.ssh_auth,
        sftp_access: resolved.sftp_access,
        rdp_mode: resolved.rdp_mode,
        rdp_resolution: resolved.rdp_resolution,
        rdp_no_nla: resolved.rdp_no_nla,
        vnc_view_only: resolved.vnc_view_only,
        web_engine: resolved.web_engine,
        web_ignore_cert_errors: resolved.web_ignore_cert_errors,
        web_auto_login: resolved.web_auto_login,
    }
}

/// Fill an empty user name, domain or password from the tree defaults
/// (Settings > Default credentials), like mRemoteNG's default credentials.
/// Covers hosts that store an explicit empty value (e.g. imported ones), which
/// normal inheritance does not replace. Key-file passphrases are left alone.
fn apply_default_credentials(
    vault: &Vault,
    tree: &rustremote_core::ConnectionTree,
    resolved: &mut ResolvedSettings,
    password: &mut Option<Zeroizing<String>>,
) -> AppResult<()> {
    let mut defaults = ResolvedSettings::default();
    defaults.apply(tree.defaults());
    let blank = |v: &Option<String>| v.as_deref().is_none_or(|s| s.trim().is_empty());
    if blank(&resolved.username) && !blank(&defaults.username) {
        resolved.username = defaults.username.clone();
    }
    if blank(&resolved.domain) && !blank(&defaults.domain) {
        resolved.domain = defaults.domain.clone();
    }
    let uses_key = matches!(resolved.ssh_auth, SshAuthMethod::PrivateKey { .. })
        && matches!(resolved.protocol, Protocol::Ssh | Protocol::Sftp);
    if password.as_ref().is_none_or(|p| p.is_empty()) && !uses_key {
        if let Some(cref) = &defaults.credential {
            *password = vault
                .get_credential(cref)?
                .map(|s| Zeroizing::new(s.expose().to_owned()));
        }
    }
    Ok(())
}

/// Resolve a target against the vault (must be unlocked for stored passwords).
pub fn resolve(vault: &Vault, target: TargetDto) -> AppResult<Endpoint> {
    let tree = vault.load_tree()?;
    match target {
        TargetDto::Node { id } => {
            let id = parse_id(&id)?;
            let node = tree
                .get(id)
                .ok_or(AppError::Invalid("node not found".into()))?;
            let NodeKind::Connection(conn) = &node.kind else {
                return Err(AppError::Invalid("node is a folder".into()));
            };
            let mut resolved = tree.resolve_settings(id)?;
            let mut password = match &resolved.credential {
                Some(cref) => vault
                    .get_credential(cref)?
                    .map(|s| Zeroizing::new(s.expose().to_owned())),
                None => None,
            };
            apply_default_credentials(vault, &tree, &mut resolved, &mut password)?;
            let port = conn.effective_port(resolved.protocol);
            Ok(from_resolved(resolved, conn.host.clone(), port, password))
        }
        TargetDto::Adhoc {
            protocol,
            host,
            port,
            username,
            password,
        } => {
            let host = host.trim().to_owned();
            if host.is_empty() {
                return Err(AppError::Invalid("host is required".into()));
            }
            let mut resolved = ResolvedSettings::default();
            resolved.apply(tree.defaults());
            resolved.protocol = protocol;
            if let Some(user) = username.filter(|u| !u.trim().is_empty()) {
                resolved.username = Some(user.trim().to_owned());
            }
            if !matches!(resolved.ssh_auth, SshAuthMethod::PrivateKey { .. }) {
                resolved.ssh_auth = SshAuthMethod::Password;
            }
            let port = port.unwrap_or_else(|| protocol.default_port());
            let mut password = password.filter(|p| !p.is_empty()).map(Zeroizing::new);
            apply_default_credentials(vault, &tree, &mut resolved, &mut password)?;
            Ok(from_resolved(resolved, host, port, password))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustremote_core::settings::{CredentialRef, Settings};
    use rustremote_core::{Connection, ConnectionTree, Inheritable};
    use rustremote_crypto::SecretString;

    #[test]
    fn empty_imported_credentials_fall_back_to_defaults() {
        let mut vault = Vault::open_in_memory().unwrap();
        vault.initialize(&SecretString::new("master")).unwrap();
        let cref = CredentialRef("own:defaults".into());
        vault
            .put_credential(&cref, &SecretString::new("default-pw"))
            .unwrap();
        let mut tree = ConnectionTree::new();
        tree.defaults_mut().username = Inheritable::Value(Some("admin".into()));
        tree.defaults_mut().domain = Inheritable::Value(Some("CORP".into()));
        tree.defaults_mut().credential = Inheritable::Value(Some(cref));
        // Like an mRemoteNG import: explicit empty user, own domain, no password.
        let settings = Settings {
            protocol: Inheritable::Value(Protocol::Rdp),
            username: Inheritable::Value(None),
            domain: Inheritable::Value(Some("BRANCH".into())),
            credential: Inheritable::Value(None),
            ..Settings::default()
        };
        let id = tree
            .add_connection(
                None,
                "srv",
                Connection {
                    host: "10.0.0.9".into(),
                    settings,
                    ..Connection::default()
                },
            )
            .unwrap();
        vault.save_tree(&tree).unwrap();

        let ep = resolve(&vault, TargetDto::Node { id: id.to_string() }).unwrap();
        assert_eq!(ep.username.as_deref(), Some("admin"));
        assert_eq!(ep.domain.as_deref(), Some("BRANCH"));
        assert_eq!(
            ep.password.as_deref().map(String::as_str),
            Some("default-pw")
        );
    }
}
