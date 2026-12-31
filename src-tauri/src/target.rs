//! Connection targets: saved tree nodes or ad-hoc Quick Connect endpoints,
//! resolved into everything a protocol needs (secrets included).

use rustremote_core::address::broken_ip;
use rustremote_core::management::page_url;
use rustremote_core::protocol::{
    RdpMode, RdpResolution, SftpAccess, SshAlgorithms, SshAuthMethod, WebEngine,
};
use rustremote_core::{
    DeviceLogin, Node, NodeId, NodeKind, Protocol, ResolvedSettings, SerialLine,
};
use rustremote_storage::Vault;
use serde::Deserialize;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::commands::tree::parse_id;
use crate::error::{AppError, AppResult};
use crate::jump::Route;
use crate::login::{adhoc_login, page_login, Login};
use crate::team::{full_tree, FullTree};

/// What the UI asks to open.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TargetDto {
    /// A saved connection node.
    Node {
        /// Node id.
        id: String,
        /// Its management page instead of the connection itself.
        #[serde(default)]
        management: bool,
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
        /// Speed and format of a serial port.
        #[serde(default)]
        serial_line: Option<SerialLine>,
    },
}

impl TargetDto {
    /// The saved connection `id`.
    pub fn node(id: String) -> Self {
        Self::Node {
            id,
            management: false,
        }
    }
}

/// Login typed at the connect prompt, used for this one connection only.
/// Has no `Debug` on purpose.
#[derive(Default, Deserialize)]
pub struct TypedLogin {
    /// User name, if it was asked for.
    pub username: Option<String>,
    /// Password, if it was asked for.
    pub password: Option<String>,
    /// Entry of the device password list chosen instead of typing.
    #[serde(default)]
    pub device: Option<Uuid>,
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
    /// Whether outdated SSH algorithms may be used, see [`Self::modern_only`].
    pub ssh_algorithms: SshAlgorithms,
    /// Whether SFTP is offered on SSH tabs.
    pub sftp_access: SftpAccess,
    /// RDP mode.
    pub rdp_mode: RdpMode,
    /// RDP resolution.
    pub rdp_resolution: RdpResolution,
    /// Embedded RDP without NLA/CredSSP.
    pub rdp_no_nla: bool,
    /// Embedded RDP without the sound of the remote computer.
    pub rdp_no_sound: bool,
    /// Embedded RDP without a shared clipboard.
    pub rdp_no_clipboard: bool,
    /// VNC without a shared clipboard.
    pub vnc_no_clipboard: bool,
    /// VNC view-only.
    pub vnc_view_only: bool,
    /// Web engine.
    pub web_engine: WebEngine,
    /// Accept invalid TLS certificates in web tabs.
    pub web_ignore_cert_errors: bool,
    /// Fill the login form of embedded web tabs.
    pub web_auto_login: bool,
    /// That was turned on for this host or its folder, not only in general.
    pub web_login_chosen: bool,
    /// Speed and format of a serial port.
    pub serial_line: SerialLine,
    /// Name of the saved connection.
    pub name: Option<String>,
    /// The password must stay inside this program, see [`Login::secrecy`].
    pub hidden: bool,
    /// Entries of the device list to choose from; see [`Login::choices`].
    pub choices: Vec<DeviceLogin>,
    /// The way there. An error only matters to who wants to connect.
    pub route: AppResult<Route>,
}

impl Endpoint {
    /// Whether no usable user name is known.
    pub fn no_username(&self) -> bool {
        self.username.as_deref().is_none_or(|u| u.trim().is_empty())
    }

    /// Whether no usable password is known.
    pub fn no_password(&self) -> bool {
        self.password.as_deref().is_none_or(|p| p.is_empty())
    }

    /// Whether an SSH connection has to do without outdated algorithms.
    pub fn modern_only(&self, vault: &Vault) -> AppResult<bool> {
        Ok(self.ssh_algorithms.modern_only(modern_ssh_only(vault)?))
    }

    /// Whether the keys of the SSH agent log in; they need no password.
    fn uses_agent(&self) -> bool {
        self.protocol.supports_sftp() && self.ssh_auth == SshAuthMethod::Agent
    }

    /// Fails for a login that must not leave this program.
    pub fn not_hidden(self) -> AppResult<Self> {
        if self.hidden {
            return Err(AppError::TeamHidden);
        }
        Ok(self)
    }

    /// Fails while the device list has several logins and none was chosen.
    fn need_choice(&mut self) -> AppResult<()> {
        if self.uses_agent() && !self.no_username() {
            return Ok(());
        }
        if self.no_password() && !self.choices.is_empty() {
            return Err(AppError::DeviceChoice {
                no_username: self.no_username(),
                choices: std::mem::take(&mut self.choices),
            });
        }
        Ok(())
    }

    /// Fill what is missing from the login typed at the prompt.
    pub fn complete(&mut self, typed: Option<TypedLogin>) {
        let Some(TypedLogin {
            username, password, ..
        }) = typed
        else {
            return;
        };
        let password = password.map(Zeroizing::new);
        if self.no_username() {
            self.username = username.map(|u| u.trim().to_owned());
        }
        if self.no_password() {
            self.password = password;
        }
    }
}

/// The app setting, for servers that are no host of the list.
pub fn modern_ssh_only(vault: &Vault) -> AppResult<bool> {
    Ok(vault.load_app_settings()?.security.modern_ssh_only)
}

fn from_login(login: Login, host: String, port: u16) -> Endpoint {
    let Login {
        resolved,
        password,
        choices,
        secrecy,
        ..
    } = login;
    let mut endpoint = Endpoint {
        protocol: resolved.protocol,
        host,
        port,
        username: resolved.username,
        password,
        domain: resolved.domain,
        ssh_auth: resolved.ssh_auth,
        ssh_algorithms: resolved.ssh_algorithms,
        sftp_access: resolved.sftp_access,
        rdp_mode: resolved.rdp_mode,
        rdp_resolution: resolved.rdp_resolution,
        rdp_no_nla: resolved.rdp_no_nla,
        rdp_no_sound: resolved.rdp_no_sound,
        rdp_no_clipboard: resolved.rdp_no_clipboard,
        vnc_no_clipboard: resolved.vnc_no_clipboard,
        vnc_view_only: resolved.vnc_view_only,
        web_engine: resolved.web_engine,
        web_ignore_cert_errors: resolved.web_ignore_cert_errors,
        web_auto_login: resolved.web_auto_login,
        web_login_chosen: false,
        serial_line: resolved.serial_line,
        name: None,
        hidden: secrecy.is_hidden(),
        choices,
        route: Ok(Route::default()),
    };
    if endpoint.hidden {
        // `mstsc.exe` gets its password through the command line of another
        // program, and nobody could type it into a browser.
        if endpoint.rdp_mode == RdpMode::ExternalMstsc {
            endpoint.rdp_mode = RdpMode::EmbeddedNative;
        }
        endpoint.web_engine = WebEngine::EmbeddedWebView;
        endpoint.web_auto_login = true;
    }
    endpoint
}

/// Resolve a target and complete it with what the person typed or chose. Fails
/// with [`AppError::DeviceChoice`] while the device list needs a choice.
pub fn resolve_with(
    vault: &Vault,
    target: TargetDto,
    typed: Option<TypedLogin>,
) -> AppResult<Endpoint> {
    let chosen = typed.as_ref().and_then(|typed| typed.device);
    let mut endpoint = resolve_chosen(vault, target, chosen)?;
    endpoint.complete(typed);
    endpoint.need_choice()?;
    Ok(endpoint)
}

/// Resolve a target against the vault (must be unlocked for stored passwords).
pub fn resolve(vault: &Vault, target: TargetDto) -> AppResult<Endpoint> {
    resolve_chosen(vault, target, None)
}

fn resolve_chosen(vault: &Vault, target: TargetDto, chosen: Option<Uuid>) -> AppResult<Endpoint> {
    resolve_in(vault, &full_tree(vault)?, target, chosen)
}

/// Resolve a saved connection of a tree that is loaded already, for work on
/// many hosts. Fails like [`resolve_with`] when the device list needs a choice.
pub fn resolve_node(vault: &Vault, tree: &FullTree, id: String) -> AppResult<Endpoint> {
    let mut endpoint = resolve_in(vault, tree, TargetDto::node(id), None)?;
    endpoint.need_choice()?;
    Ok(endpoint)
}

/// Whether the automatic login of a web page was turned on for this host or a
/// folder above it, and not only in the settings for all of them.
fn chosen_for(tree: &FullTree, id: NodeId, node: &Node) -> AppResult<bool> {
    let set = |node: &Node| !node.settings().web_auto_login.is_inherit();
    Ok(set(node)
        || tree
            .ancestors(id)?
            .into_iter()
            .any(|above| tree.get(above).is_some_and(set)))
}

fn resolve_in(
    vault: &Vault,
    tree: &FullTree,
    target: TargetDto,
    chosen: Option<Uuid>,
) -> AppResult<Endpoint> {
    let saved = match &target {
        TargetDto::Node { id, .. } => Some(parse_id(id)?),
        TargetDto::Adhoc { .. } => None,
    };
    let mut endpoint = resolve_host(vault, tree, target, chosen)?;
    if let Some(id) = saved {
        endpoint.route = Route::of(vault, tree, id);
    }
    Ok(endpoint)
}

/// The jump server `id` of another host, without the way to it. `chosen` is an
/// entry of the device list.
pub fn resolve_jump(
    vault: &Vault,
    tree: &FullTree,
    id: NodeId,
    chosen: Option<Uuid>,
) -> AppResult<Endpoint> {
    resolve_host(vault, tree, TargetDto::node(id.to_string()), chosen)
}

/// Everything but [`Endpoint::route`].
fn resolve_host(
    vault: &Vault,
    tree: &FullTree,
    target: TargetDto,
    chosen: Option<Uuid>,
) -> AppResult<Endpoint> {
    // Only an entry offered for this very address can be chosen.
    let choose = |mut login: Login| -> AppResult<Login> {
        let entry = login.choices.iter().find(|e| Some(e.id) == chosen).cloned();
        if let Some(entry) = entry {
            login.take_device(vault, &entry)?;
        }
        Ok(login)
    };
    match target {
        TargetDto::Node { id, management } => {
            let id = parse_id(&id)?;
            let node = tree
                .get(id)
                .ok_or(AppError::Invalid("node not found".into()))?;
            let NodeKind::Connection(conn) = &node.kind else {
                return Err(AppError::Invalid("node is a folder".into()));
            };
            if management {
                let resolved = tree.resolve_settings(id)?;
                let url = resolved
                    .management
                    .as_deref()
                    .and_then(|page| page_url(&conn.host, page))
                    .ok_or(AppError::ManagementAddress)?;
                let mut own = tree.login(vault, id)?;
                if tree.keeps_password(id) {
                    // RDP proves the domain password, a page would be given it.
                    own.password = None;
                }
                let login = choose(page_login(vault, tree, id, own, &url)?)?;
                let mut endpoint = from_login(login, url, Protocol::Web.default_port());
                endpoint.web_auto_login = true;
                return Ok(endpoint);
            }
            let mut login = choose(tree.login(vault, id)?)?;
            let logs_in = login.resolved.web_auto_login;
            let chosen = logs_in && chosen_for(tree, id, node)?;
            if logs_in && !chosen {
                login.keep_general_password();
            }
            let port = conn.effective_port(login.resolved.protocol);
            let mut endpoint = from_login(login, conn.host.clone(), port);
            endpoint.name = Some(node.name.clone());
            endpoint.web_login_chosen = chosen;
            Ok(endpoint)
        }
        TargetDto::Adhoc {
            protocol,
            host,
            port,
            username,
            password,
            serial_line,
        } => {
            let host = host.trim().to_owned();
            if host.is_empty() {
                return Err(AppError::Invalid("host is required".into()));
            }
            if broken_ip(&host) {
                return Err(AppError::BadIp);
            }
            let mut resolved = ResolvedSettings::default();
            resolved.apply(tree.defaults());
            resolved.protocol = protocol;
            if let Some(line) = serial_line {
                resolved.serial_line = line;
            }
            let port = port.unwrap_or_else(|| protocol.default_port());
            let username = username.as_deref().map(str::trim).filter(|u| !u.is_empty());
            let password = password.filter(|p| !p.is_empty()).map(Zeroizing::new);
            // Who types a password wants to log in with it.
            if password.is_some() && resolved.ssh_auth == SshAuthMethod::Agent {
                resolved.ssh_auth = SshAuthMethod::Password;
            }
            let login = adhoc_login(vault, tree, resolved, &host, username, password)?;
            let mut login = choose(login)?;
            login.keep_general_password();
            Ok(from_login(login, host, port))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_login_fills_only_what_is_missing() {
        let vault = Vault::open_in_memory().unwrap();
        let adhoc = |username: Option<&str>| {
            let target = TargetDto::Adhoc {
                protocol: Protocol::Ssh,
                host: "192.0.2.1".into(),
                port: None,
                username: username.map(Into::into),
                password: None,
                serial_line: None,
            };
            resolve(&vault, target).unwrap()
        };
        let typed = || {
            Some(TypedLogin {
                username: Some(" alice ".into()),
                password: Some("pw".into()),
                device: None,
            })
        };
        let mut ep = adhoc(None);
        assert!(ep.no_username() && ep.no_password());
        ep.complete(typed());
        assert_eq!(ep.username.as_deref(), Some("alice"));
        assert_eq!(ep.password.as_deref().map(String::as_str), Some("pw"));

        let mut ep = adhoc(Some("bob"));
        ep.complete(typed());
        assert_eq!(ep.username.as_deref(), Some("bob"));
    }

    #[test]
    fn old_ssh_devices_can_be_an_exception_from_the_setting() {
        let mut vault = Vault::open_in_memory().unwrap();
        let mut tree = ConnectionTree::new();
        let folder = tree.add_folder(None, "old").unwrap();
        let mut add = |parent, choice| {
            let host = Connection {
                host: "192.0.2.1".into(),
                settings: Settings {
                    ssh_algorithms: choice,
                    ..Settings::default()
                },
                ..Connection::default()
            };
            tree.add_connection(parent, "switch", host).unwrap()
        };
        let plain = add(None, Inheritable::Inherit);
        let inside = add(Some(folder), Inheritable::Inherit);
        let general = add(Some(folder), Inheritable::Value(SshAlgorithms::General));
        let strict = add(Some(folder), Inheritable::Value(SshAlgorithms::ModernOnly));
        tree.get_mut(folder).unwrap().settings_mut().ssh_algorithms =
            Inheritable::Value(SshAlgorithms::AllowOld);
        vault.save_tree(&tree).unwrap();
        let modern = |target| {
            let ep = resolve(&vault, target).unwrap();
            ep.modern_only(&vault).unwrap()
        };
        let quick = || TargetDto::Adhoc {
            protocol: Protocol::Ssh,
            host: "192.0.2.1".into(),
            port: None,
            username: None,
            password: None,
            serial_line: None,
        };
        for on in [false, true] {
            let mut settings = vault.load_app_settings().unwrap();
            settings.security.modern_ssh_only = on;
            vault.save_app_settings(settings).unwrap();
            assert_eq!(modern(quick()), on);
            for (id, expected) in [(plain, on), (inside, false), (general, on), (strict, true)] {
                assert_eq!(modern(TargetDto::node(id.to_string())), expected, "{on}");
            }
        }
    }

    #[test]
    fn the_general_web_login_sends_no_general_password() {
        let mut vault = Vault::open_in_memory().unwrap();
        vault.initialize(&SecretString::new("master")).unwrap();
        let secret = |name: &str| {
            let cref = CredentialRef(name.into());
            vault
                .put_credential(&cref, &SecretString::new(name))
                .unwrap();
            Inheritable::Value(Some(cref))
        };
        let web = Inheritable::Value(Protocol::Web);
        let mut tree = ConnectionTree::new();
        *tree.defaults_mut() = Settings {
            username: Inheritable::Value(Some("admin".into())),
            credential: secret("general"),
            web_auto_login: Inheritable::Value(true),
            web_ignore_cert_errors: Inheritable::Value(true),
            ..Settings::default()
        };
        let mut add = |settings: Settings| {
            let host = Connection {
                host: "https://192.0.2.7".into(),
                port: None,
                description: None,
                settings: Settings {
                    protocol: web.clone(),
                    ..settings
                },
            };
            tree.add_connection(None, "web", host).unwrap()
        };
        let general = add(Settings::default());
        let own = add(Settings {
            credential: secret("own"),
            ..Settings::default()
        });
        let chosen = add(Settings {
            web_auto_login: Inheritable::Value(true),
            ..Settings::default()
        });
        let refused = add(Settings {
            credential: secret("own"),
            web_auto_login: Inheritable::Value(false),
            ..Settings::default()
        });
        vault.save_tree(&tree).unwrap();
        for (id, logs_in) in [
            (general, false),
            (own, true),
            (chosen, true),
            (refused, false),
        ] {
            let ep = resolve(&vault, TargetDto::node(id.to_string())).unwrap();
            assert_eq!(ep.web_auto_login, logs_in);
            assert_eq!(ep.web_login_chosen, id == chosen);
            assert!(ep.web_ignore_cert_errors && ep.password.is_some());
        }
    }

    use rustremote_core::settings::{CredentialRef, Settings};
    use rustremote_core::{Connection, ConnectionTree, Inheritable};
    use rustremote_crypto::SecretString;

    #[test]
    fn a_device_login_is_chosen_only_for_its_own_address() {
        let mut vault = Vault::open_in_memory().unwrap();
        vault.initialize(&SecretString::new("master")).unwrap();
        let mut add = |ip: &str, user: &str| {
            let entry = DeviceLogin::checked(Uuid::new_v4(), ip, "", None, user).unwrap();
            let id = entry.id;
            let password = SecretString::new(format!("{user}-pw"));
            vault
                .update_device_logins(&[(entry, Some(password))], &[])
                .unwrap();
            id
        };
        let (a, _) = (add("192.0.2.5", "a"), add("192.0.2.5", "b"));
        let foreign = add("192.0.2.6", "c");
        let open = |typed: Option<TypedLogin>| {
            let target = TargetDto::Adhoc {
                protocol: Protocol::Ssh,
                host: "192.0.2.5".into(),
                port: None,
                username: None,
                password: None,
                serial_line: None,
            };
            resolve_with(&vault, target, typed).map(|ep| {
                let password = ep.password.map(|p| p.to_string());
                (
                    ep.username.unwrap_or_default(),
                    password.unwrap_or_default(),
                )
            })
        };
        let device = |id| {
            Some(TypedLogin {
                device: Some(id),
                ..TypedLogin::default()
            })
        };
        let users = |result: AppResult<_>| match result {
            Err(AppError::DeviceChoice {
                choices,
                no_username: true,
            }) => choices.into_iter().map(|e| e.username).collect::<Vec<_>>(),
            _ => Vec::new(),
        };
        assert_eq!(users(open(None)), ["a", "b"]);
        assert_eq!(open(device(a)).unwrap(), ("a".into(), "a-pw".into()));
        assert_eq!(users(open(device(foreign))), ["a", "b"]);
        // Something else can still be typed.
        let typed = TypedLogin {
            username: Some("d".into()),
            password: Some("typed".into()),
            device: None,
        };
        assert_eq!(open(Some(typed)).unwrap(), ("d".into(), "typed".into()));
    }

    #[test]
    fn an_agent_login_needs_no_choice_between_passwords() {
        let mut vault = Vault::open_in_memory().unwrap();
        vault.initialize(&SecretString::new("master")).unwrap();
        for user in ["a", "b"] {
            let entry = DeviceLogin::checked(Uuid::new_v4(), "192.0.2.5", "", None, user).unwrap();
            let password = Some(SecretString::new("pw"));
            vault
                .update_device_logins(&[(entry, password)], &[])
                .unwrap();
        }
        let mut tree = ConnectionTree::new();
        tree.defaults_mut().ssh_auth = Inheritable::Value(SshAuthMethod::Agent);
        vault.save_tree(&tree).unwrap();
        let open = |username: Option<&str>, password: Option<&str>| {
            let target = TargetDto::Adhoc {
                protocol: Protocol::Ssh,
                host: "192.0.2.5".into(),
                port: None,
                username: username.map(Into::into),
                password: password.map(Into::into),
                serial_line: None,
            };
            resolve_with(&vault, target, None)
        };
        // Quick Connect follows the default, unless a password was typed.
        let ep = open(Some("root"), None).ok().unwrap();
        assert_eq!(ep.ssh_auth, SshAuthMethod::Agent);
        let ep = open(Some("root"), Some("typed")).ok().unwrap();
        assert_eq!(ep.ssh_auth, SshAuthMethod::Password);
        // Without a user name the list can still help.
        assert!(matches!(
            open(None, None),
            Err(AppError::DeviceChoice { .. })
        ));
    }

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

        let ep = resolve(&vault, TargetDto::node(id.to_string())).unwrap();
        assert_eq!(ep.username.as_deref(), Some("admin"));
        assert_eq!(ep.domain.as_deref(), Some("BRANCH"));
        assert_eq!(
            ep.password.as_deref().map(String::as_str),
            Some("default-pw")
        );
    }
}
