//! Open Windows shares of a host (`\\host\c$`) in File Explorer. Windows only.
//!
//! Windows is given the login of the vault first; File Explorer then uses that
//! connection. The rules are in `rustremote_core::smb`.

use std::time::Duration;

use rustremote_core::app_settings::SmbSettings;
use rustremote_core::health::HealthStatus;
use rustremote_core::protocol::SshAuthMethod;
use rustremote_core::smb::{Share, SmbError, SmbHost};
use rustremote_core::{NodeId, Protocol};
use rustremote_proto_ssh::health::probe_tcp_port;
use serde::{Deserialize, Serialize};
use tauri::State;
use zeroize::Zeroizing;

use crate::error::{AppError, AppResult};
use crate::state::{with_vault, AppState};
use crate::target::{resolve, Endpoint, TargetDto};

/// Whether this build can open shares.
pub const AVAILABLE: bool = cfg!(windows);

const SMB_PORT: u16 = 445;
/// Windows itself waits 30 s and more when a firewall drops the packets.
const PORT_TIMEOUT: Duration = Duration::from_millis(2500);

/// Login typed in the share login window, used once and never stored.
/// Has no `Debug` on purpose.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmbCredentials {
    #[serde(default)]
    username: String,
    domain: Option<String>,
    #[serde(default)]
    password: String,
    /// Use the login of the Windows session instead of the fields.
    #[serde(default)]
    windows_session: bool,
}

/// Quick Connect tab the share is opened from: it has no saved node.
/// Has no `Debug` on purpose.
#[derive(Deserialize)]
pub struct QuickLogin {
    protocol: Protocol,
    username: Option<String>,
    password: Option<String>,
}

/// Result of [`smb_open_share`].
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum SmbOpened {
    /// File Explorer was started.
    Opened {
        /// Opened path.
        path: String,
        /// The app runs as administrator and could not connect in the session of
        /// File Explorer, which may ask for a login.
        elevated: bool,
    },
    /// No complete login is stored; the UI asks for one.
    CredentialsRequired {
        /// Stored user name, if any.
        username: Option<String>,
        /// Stored domain, if any.
        domain: Option<String>,
    },
}

/// Result of [`smb_disconnect_host`].
#[derive(Debug, Serialize)]
pub struct SmbDisconnected {
    /// Number of closed connections.
    closed: usize,
    /// Connections left alone: files are open on them, or they are mapped drives.
    kept: Vec<String>,
}

/// Who to log in to the server as.
#[cfg_attr(not(windows), allow(dead_code))]
pub enum SmbLogin {
    /// The user signed in to Windows.
    WindowsSession,
    /// This user.
    User {
        username: String,
        domain: Option<String>,
        password: Zeroizing<String>,
    },
}

impl SmbLogin {
    pub(super) fn typed(creds: SmbCredentials) -> Option<Self> {
        let password = Zeroizing::new(creds.password);
        if creds.windows_session {
            return Some(Self::WindowsSession);
        }
        (!creds.username.trim().is_empty() && !password.is_empty()).then_some(Self::User {
            username: creds.username,
            domain: creds.domain,
            password,
        })
    }

    /// The account by name, for records. Never the password.
    pub fn account(&self) -> String {
        match self {
            Self::WindowsSession => {
                let of = |name| std::env::var(name).unwrap_or_default();
                format!(r"{}\{}", of("USERDOMAIN"), of("USERNAME"))
            }
            Self::User {
                username,
                domain: Some(domain),
                ..
            } if !domain.is_empty() && !username.contains(['\\', '@']) => {
                format!(r"{domain}\{username}")
            }
            Self::User { username, .. } => username.clone(),
        }
    }

    /// The login of the connection, or what is known of it.
    pub(super) fn stored(ep: Endpoint) -> Result<Self, SmbOpened> {
        // With a key file, the stored secret is the passphrase of the key: it
        // must not be sent to a server.
        let passphrase = matches!(ep.protocol, Protocol::Ssh | Protocol::Sftp)
            && matches!(ep.ssh_auth, SshAuthMethod::PrivateKey { .. });
        let known = !ep.no_username() && !ep.no_password() && !passphrase;
        match (ep.username, ep.password) {
            (Some(username), Some(password)) if known => Ok(Self::User {
                username,
                domain: ep.domain,
                password,
            }),
            (username, _) => Err(SmbOpened::CredentialsRequired {
                username,
                domain: ep.domain,
            }),
        }
    }
}

/// Open `share` (empty or `ROOT`: all shares) of a saved connection, or of
/// `host_override`, with its stored login or `one_time_creds`.
#[tauri::command]
pub async fn smb_open_share(
    node_id: Option<String>,
    host_override: Option<String>,
    share: String,
    one_time_creds: Option<SmbCredentials>,
    quick_connect: Option<QuickLogin>,
    state: State<'_, AppState>,
) -> AppResult<SmbOpened> {
    if !AVAILABLE {
        return Err(not_available());
    }
    let share = Share::parse(&share)?;
    let asked = Asked {
        node_id,
        host_override,
        one_time_creds,
        quick_connect,
    };
    let (host, login, settings) = asked.find(&state).await?;
    if settings.require_encryption && share == Share::Root {
        return Err(SmbError::OneShare.into());
    }
    let login = match login {
        Ok(login) => login,
        Err(required) => return Ok(required),
    };
    tokio::task::spawn_blocking(move || open(&host, &share, &login, settings.require_encryption))
        .await?
}

/// A host as the UI names it, and the login typed for it.
pub(super) struct Asked {
    pub node_id: Option<String>,
    pub host_override: Option<String>,
    pub one_time_creds: Option<SmbCredentials>,
    pub quick_connect: Option<QuickLogin>,
}

impl Asked {
    /// Address and login of the host, after a look at its port. The login may
    /// be incomplete: then the UI asks for one.
    pub async fn find(
        self,
        state: &AppState,
    ) -> AppResult<(SmbHost, Result<SmbLogin, SmbOpened>, SmbSettings)> {
        let Self {
            node_id,
            host_override,
            one_time_creds,
            quick_connect,
        } = self;
        let typed = one_time_creds.and_then(SmbLogin::typed);
        let target = target_of(node_id, host_override.as_deref(), quick_connect);
        let (endpoint, settings) = with_vault(state.vault_slot(), move |vault| {
            if !vault.is_unlocked() {
                return Err(AppError::VaultClosed);
            }
            let settings = vault.load_app_settings()?.smb;
            if !settings.enabled {
                return Err(SmbError::Off.into());
            }
            Ok((resolve(vault, target)?, settings))
        })
        .await?;
        if endpoint.hidden && host_override.as_ref().is_some_and(|h| *h != endpoint.host) {
            // A shared login is for the host the list names.
            return Err(AppError::TeamHidden);
        }
        let host = SmbHost::parse(host_override.as_deref().unwrap_or(&endpoint.host))?;
        check_port(&host, SMB_PORT, PORT_TIMEOUT).await?;
        let login = typed.map_or_else(|| SmbLogin::stored(endpoint), Ok);
        Ok((host, login, settings))
    }
}

/// The saved connection `node_id`, else the host of a Quick Connect tab.
pub(super) fn target_of(
    node_id: Option<String>,
    host: Option<&str>,
    quick_connect: Option<QuickLogin>,
) -> TargetDto {
    if let Some(id) = node_id {
        return TargetDto::node(id);
    }
    let (protocol, username, password) = quick_connect.map_or((Protocol::Ssh, None, None), |q| {
        (q.protocol, q.username, q.password)
    });
    TargetDto::Adhoc {
        protocol,
        host: host.unwrap_or_default().to_owned(),
        port: None,
        username,
        password,
        serial_line: None,
    }
}

/// Close the connections of this Windows session to the shares of `host`.
#[tauri::command]
pub async fn smb_disconnect_host(host: String) -> AppResult<SmbDisconnected> {
    if !AVAILABLE {
        return Err(not_available());
    }
    let host = SmbHost::parse(&host)?;
    tokio::task::spawn_blocking(move || disconnect(&host)).await?
}

pub(super) fn not_available() -> AppError {
    AppError::Unsupported("Windows shares can only be opened on Windows".into())
}

async fn check_port(host: &SmbHost, port: u16, timeout: Duration) -> Result<(), SmbError> {
    match probe_tcp_port(NodeId::new(), &host.address, port, timeout)
        .await
        .status
    {
        HealthStatus::Up { .. } => Ok(()),
        HealthStatus::Down { reason } => Err(SmbError::PortClosed {
            host: host.address.clone(),
            reason,
        }),
        HealthStatus::Unknown => Err(SmbError::PortClosed {
            host: host.address.clone(),
            reason: String::new(),
        }),
    }
}

/// Connect to `share` as `login`; with `encrypt` only if the connection is
/// encrypted. Belongs to the Windows session of the calling thread.
#[cfg(windows)]
pub(super) fn log_in(
    host: &SmbHost,
    share: &Share,
    login: &SmbLogin,
    encrypt: bool,
) -> Result<(), SmbError> {
    use crate::smb;
    use rustremote_core::smb::{connect_first, login_names, SmbFailure, NO_ERROR};

    let target = share.login_path(host);
    let disk = matches!(share, Share::Named(_));
    let release = || {
        smb::cancel(&target);
        smb::cancel(&Share::Root.login_path(host));
    };
    let attempt = || match login {
        SmbLogin::WindowsSession => connect_first(
            &[()],
            |()| smb::connect(&target, disk, None, encrypt),
            release,
        ),
        SmbLogin::User {
            username,
            domain,
            password,
        } => {
            let password = smb::wide(password);
            connect_first(
                &login_names(host, domain.as_deref(), username),
                |name| smb::connect(&target, disk, Some((name, &password)), encrypt),
                release,
            )
        }
    };
    let mut code = attempt();
    // The login to `IPC$` carries no files, and nothing can be opened there.
    if encrypt && disk && code == NO_ERROR && !smb::is_encrypted(&target) {
        // Windows keeps a connection that was made without encryption before.
        release();
        code = attempt();
        if code == NO_ERROR && !smb::is_encrypted(&target) {
            smb::cancel(&target);
            return Err(SmbError::NotEncrypted { target });
        }
    }
    if code == NO_ERROR {
        return Ok(());
    }
    let system = std::io::Error::from_raw_os_error(code as i32).to_string();
    // The code is in the message already.
    let system = system.replace(&format!(" (os error {code})"), "");
    Err(match SmbFailure::from_code(code, share) {
        SmbFailure::Other if encrypt => SmbError::EncryptionFailed {
            target,
            code,
            system,
        },
        failure => SmbError::Failed {
            failure,
            target,
            code,
            system,
        },
    })
}

#[cfg(windows)]
fn open(host: &SmbHost, share: &Share, login: &SmbLogin, encrypt: bool) -> AppResult<SmbOpened> {
    let mut session = crate::smb::ExplorerSession::find();
    session.run(|| log_in(host, share, login, encrypt))?;
    let path = share.explorer_path(host);
    if encrypt && session.out_of_reach {
        // File Explorer would make a connection of its own, without encryption.
        return Err(SmbError::NotEncrypted { target: path }.into());
    }
    // The connection stays: File Explorer works through it.
    session.open(&path)?;
    tracing::info!("smb: opened {path}");
    Ok(SmbOpened::Opened {
        path,
        elevated: session.out_of_reach,
    })
}

#[cfg(windows)]
fn disconnect(host: &SmbHost) -> AppResult<SmbDisconnected> {
    use crate::smb;
    use rustremote_core::smb::NO_ERROR;

    /// Files are open on the connection.
    const BUSY: [u32; 2] = [2401, 2404];

    let prefix = format!(r"{}\", Share::Root.explorer_path(host)).to_lowercase();
    let mut kept = Vec::new();
    let mut paths: Vec<String> = Vec::new();
    let mut session = smb::ExplorerSession::find();
    for found in session.run(smb::connections) {
        if !found.path.to_lowercase().starts_with(&prefix) {
            continue;
        }
        match found.drive {
            Some(drive) => kept.push(format!("{drive} ({})", found.path)),
            None => paths.push(found.path),
        }
    }
    // Windows does not list every connection; IPC$ carries the login, so it goes last.
    for share in ["C$", "D$", "ADMIN$", "IPC$"] {
        let path = format!(r"{}\{share}", Share::Root.explorer_path(host));
        paths.retain(|p| !p.eq_ignore_ascii_case(&path));
        paths.push(path);
    }
    let mut closed = 0;
    session.run(|| {
        for path in paths {
            match smb::cancel(&path) {
                NO_ERROR => closed += 1,
                code if BUSY.contains(&code) => kept.push(path),
                // Not connected.
                _ => {}
            }
        }
    });
    tracing::info!("smb: {closed} connections closed, {} kept", kept.len());
    Ok(SmbDisconnected { closed, kept })
}

#[cfg(not(windows))]
fn open(_: &SmbHost, _: &Share, _: &SmbLogin, _: bool) -> AppResult<SmbOpened> {
    Err(not_available())
}

#[cfg(not(windows))]
fn disconnect(_: &SmbHost) -> AppResult<SmbDisconnected> {
    Err(not_available())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustremote_storage::Vault;

    #[test]
    fn an_account_is_named_with_its_domain_once() {
        let name = |username: &str, domain: Option<&str>| {
            SmbLogin::User {
                username: username.into(),
                domain: domain.map(Into::into),
                password: Zeroizing::new("x".into()),
            }
            .account()
        };
        assert_eq!(name("ops", Some("FIRMA")), r"FIRMA\ops");
        assert_eq!(name(r"FIRMA\ops", Some("FIRMA")), r"FIRMA\ops");
        assert_eq!(name("ops@firma.local", Some("FIRMA")), "ops@firma.local");
        assert_eq!(name("ops", Some("")), "ops");
        assert_eq!(name("ops", None), "ops");
    }

    fn endpoint(username: Option<&str>, password: Option<&str>) -> Endpoint {
        let vault = Vault::open_in_memory().unwrap();
        let target = TargetDto::Adhoc {
            protocol: Protocol::Ssh,
            host: "srv".into(),
            port: None,
            username: username.map(Into::into),
            password: password.map(Into::into),
            serial_line: None,
        };
        resolve(&vault, target).unwrap()
    }

    fn typed(json: &str) -> Option<SmbLogin> {
        SmbLogin::typed(serde_json::from_str(json).unwrap())
    }

    fn required(username: Option<&str>) -> SmbOpened {
        SmbOpened::CredentialsRequired {
            username: username.map(Into::into),
            domain: None,
        }
    }

    #[test]
    fn an_incomplete_login_is_asked_for() {
        assert!(SmbLogin::stored(endpoint(Some("ali"), Some("pw"))).is_ok());
        for (user, password) in [(Some("ali"), None), (None, Some("pw")), (None, None)] {
            let result = SmbLogin::stored(endpoint(user, password));
            assert_eq!(result.err(), Some(required(user)));
        }
    }

    #[test]
    fn the_passphrase_of_a_key_is_never_used_as_a_password() {
        let mut ep = endpoint(Some("root"), Some("passphrase"));
        ep.ssh_auth = SshAuthMethod::PrivateKey {
            path: "id_ed25519".into(),
        };
        assert_eq!(SmbLogin::stored(ep).err(), Some(required(Some("root"))));
    }

    #[test]
    fn typed_logins_are_used_when_complete() {
        assert!(matches!(
            typed(r#"{"username":"ali","domain":null,"password":"pw"}"#),
            Some(SmbLogin::User { .. })
        ));
        assert!(typed(r#"{"username":" ","password":"pw"}"#).is_none());
        assert!(typed(r#"{"username":"ali","password":""}"#).is_none());
        assert!(matches!(
            typed(r#"{"windowsSession":true}"#),
            Some(SmbLogin::WindowsSession)
        ));
    }

    #[tokio::test]
    async fn a_closed_port_is_reported_before_windows_is_asked() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let host = SmbHost::parse("127.0.0.1").unwrap();
        let limit = Duration::from_secs(3);
        assert_eq!(check_port(&host, port, limit).await, Ok(()));
        drop(listener);
        assert!(matches!(
            check_port(&host, port, limit).await,
            Err(SmbError::PortClosed { .. })
        ));
    }

    #[test]
    fn results_for_the_ui() {
        let opened = SmbOpened::Opened {
            path: r"\\srv\c$".into(),
            elevated: false,
        };
        assert_eq!(
            serde_json::to_string(&opened).unwrap(),
            r#"{"status":"opened","path":"\\\\srv\\c$","elevated":false}"#
        );
        assert_eq!(
            serde_json::to_string(&required(Some("ali"))).unwrap(),
            r#"{"status":"credentials_required","username":"ali","domain":null}"#
        );
    }
}
