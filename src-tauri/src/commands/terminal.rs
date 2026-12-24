//! SSH and serial terminal tabs. Output is streamed over a Tauri [`Channel`].

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use rustremote_core::app_settings::LoggingSettings;
use rustremote_core::protocol::{SftpAccess, SshAuthMethod};
use rustremote_core::{Protocol, SerialLine};
use rustremote_proto_serial::{SerialEvent, SerialTerminal};
use rustremote_proto_ssh::agent::{list_agents, AgentInfo};
use rustremote_proto_ssh::{
    HostKeyPolicy, LoginQuestions, ProtoSshError, SshConnectConfig, SshCredentials, SshSession,
    TerminalEvent,
};
use tauri::ipc::Channel;
use tauri::{Manager as _, State};
use tokio::sync::mpsc;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::dto::{LoginPromptDto, TerminalEventDto};
use crate::error::{AppError, AppResult};
use crate::session_log::TerminalLog;
use crate::state::{parse_session, with_vault, AppState, SessionEntry, TabTerminal};
use crate::target::{Endpoint, TargetDto, TypedLogin};
use crate::terminal_output::TerminalOutput;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const KEEPALIVE: Duration = Duration::from_secs(30);
const SFTP_PROBE_TIMEOUT: Duration = Duration::from_secs(3);

/// Everything needed to start a terminal, resolved from the vault.
enum Plan {
    Ssh {
        config: SshConnectConfig,
        sftp: SftpAccess,
    },
    Serial {
        port: String,
        line: SerialLine,
        /// What the log file is named after.
        log_name: String,
    },
}

fn plan_for(ep: Endpoint, vault: &rustremote_storage::Vault) -> AppResult<Plan> {
    match ep.protocol {
        Protocol::Telnet => Err(AppError::Unsupported("Telnet connections".into())),
        Protocol::Ssh | Protocol::Sftp => {
            // A key file may need no passphrase and an agent asks by itself: only
            // a password login asks for one.
            let no_password = matches!(ep.ssh_auth, SshAuthMethod::Password) && ep.no_password();
            if let Some(missing) = AppError::missing_login(ep.no_username(), no_password) {
                return Err(missing);
            }
            let username = ep.username.unwrap_or_default();
            let credentials = match &ep.ssh_auth {
                SshAuthMethod::Password => {
                    SshCredentials::Password(ep.password.unwrap_or_default())
                }
                SshAuthMethod::PrivateKey { path } => SshCredentials::PrivateKeyFile {
                    path: PathBuf::from(path),
                    passphrase: ep.password,
                },
                SshAuthMethod::Agent => SshCredentials::Agent { socket: None },
            };
            let pinned = vault.known_host(&ep.host, ep.port)?;
            let host_key_policy = HostKeyPolicy::PinnedSha256(pinned.unwrap_or_default());
            // An SFTP connection is a request for SFTP in itself.
            let sftp = if ep.protocol == Protocol::Sftp {
                SftpAccess::On
            } else {
                ep.sftp_access
            };
            Ok(Plan::Ssh {
                config: SshConnectConfig {
                    host: ep.host,
                    port: ep.port,
                    username,
                    credentials,
                    host_key_policy,
                    connect_timeout: CONNECT_TIMEOUT,
                    keepalive_interval: Some(KEEPALIVE),
                },
                sftp,
            })
        }
        Protocol::Serial => Ok(Plan::Serial {
            // One cable serves many devices: the port alone does not say which.
            log_name: match &ep.name {
                Some(name) => format!("{} {name}", ep.host),
                None => ep.host.clone(),
            },
            port: ep.host,
            line: ep.serial_line,
        }),
        other => Err(AppError::Unsupported(format!(
            "{other:?} is not a terminal protocol"
        ))),
    }
}

/// Decide about the key of a host whose connection was refused because no key
/// (or another one) is pinned: pin it on first use, or tell the UI to ask.
pub(super) fn accept_host_key(
    vault: &rustremote_storage::Vault,
    host: String,
    port: u16,
    fingerprint: String,
) -> AppResult<()> {
    if vault
        .known_host(&host, port)?
        .is_some_and(|known| known != fingerprint)
    {
        return Err(AppError::HostKeyChanged {
            host,
            port,
            fingerprint,
        });
    }
    if vault.load_app_settings()?.security.confirm_new_host_keys {
        return Err(AppError::HostKeyUnknown {
            host,
            port,
            fingerprint,
        });
    }
    vault.trust_host(&host, port, &fingerprint)?;
    Ok(())
}

/// Connect, pinning the key of a new host first if the settings allow it. The
/// refused first attempt ends before authentication, so no credential is sent
/// to a key that is not pinned.
async fn connect_ssh(
    config: SshConnectConfig,
    questions: Option<LoginQuestions>,
    state: &AppState,
) -> AppResult<SshSession> {
    let mut retry = config.clone();
    match SshSession::connect_asking(config, questions.clone()).await {
        Err(ProtoSshError::HostKeyRejected { fingerprint, .. }) => {
            let (host, port, key) = (retry.host.clone(), retry.port, fingerprint.clone());
            with_vault(state.vault_slot(), move |vault| {
                accept_host_key(vault, host, port, key)
            })
            .await?;
            retry.host_key_policy = HostKeyPolicy::PinnedSha256(fingerprint);
            Ok(SshSession::connect_asking(retry, questions).await?)
        }
        other => Ok(other?),
    }
}

/// How to connect to an SSH host without anyone to ask: what a login needs
/// beyond the stored one is an error.
pub(super) fn unattended(
    ep: Endpoint,
    vault: &rustremote_storage::Vault,
) -> AppResult<SshConnectConfig> {
    if ep.protocol != Protocol::Ssh {
        return Err(AppError::Invalid("not an SSH connection".into()));
    }
    match plan_for(ep, vault)? {
        Plan::Ssh { config, .. } => Ok(config),
        Plan::Serial { .. } => Err(AppError::Invalid("not an SSH connection".into())),
    }
}

/// Connect with the plan of [`unattended`], under the same host key rules as a tab.
pub(super) async fn connect_unattended(
    config: SshConnectConfig,
    state: &AppState,
) -> AppResult<SshSession> {
    connect_ssh(config, None, state).await
}

/// [`connect_ssh`], passing what the server asks during the login on to the tab.
async fn connect_and_ask(
    config: SshConnectConfig,
    on_event: &Channel<TerminalEventDto>,
    state: &AppState,
) -> AppResult<SshSession> {
    let (tx, mut questions) = mpsc::channel(1);
    let connect = connect_ssh(config, Some(tx), state);
    tokio::pin!(connect);
    let mut waiting = None;
    let result = loop {
        tokio::select! {
            result = &mut connect => break result,
            Some(question) = questions.recv() => {
                let id = Uuid::new_v4();
                let event = TerminalEventDto::LoginQuestion {
                    id: id.to_string(),
                    title: question.title.clone(),
                    text: question.text.clone(),
                    prompts: question
                        .prompts
                        .iter()
                        .map(|p| LoginPromptDto { text: p.text.clone(), hidden: p.hidden })
                        .collect(),
                };
                // Without a tab to answer the question is dropped, which cancels.
                if on_event.send(event).is_ok() {
                    state.add_question(id, question.into_answer());
                    waiting = Some(id);
                }
            }
        }
    };
    // The server may have hung up in the meantime.
    if let Some(id) = waiting {
        state.take_question(id);
    }
    result
}

/// Answer a question of the server during the login, one text per prompt.
/// `None` cancels the login. Nothing of it is stored.
#[tauri::command]
pub fn terminal_answer(
    id: String,
    answers: Option<Vec<String>>,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let id = parse_session(&id)?;
    let answers: Option<Vec<_>> = answers.map(|a| a.into_iter().map(Zeroizing::new).collect());
    let sender = state.take_question(id);
    if let (Some(sender), Some(answers)) = (sender, answers) {
        // The login has ended already: its own error says why.
        let _ = sender.send(answers);
    }
    Ok(())
}

/// Connect a terminal tab for a connection node.
///
/// Returns the new session id. SSH host keys are pinned in the vault. The key of a
/// new host is pinned on first use, unless the user chose to confirm new keys; then
/// it fails with `host_key_unknown`. A changed key always fails with
/// `host_key_changed`. The UI asks the user and calls [`ssh_trust_host`].
///
/// `log` is the tab's own choice about session logging; without one the setting
/// decides. `login` was typed at the prompt after `login_required`,
/// `username_required` or `password_required`; it is not stored.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn terminal_open(
    target: TargetDto,
    cols: u32,
    rows: u32,
    log: Option<bool>,
    login: Option<TypedLogin>,
    on_event: Channel<TerminalEventDto>,
    webview: tauri::Webview,
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> AppResult<String> {
    let (plan, logging) = with_vault(state.vault_slot(), move |vault| {
        let endpoint = crate::target::resolve_with(vault, target, login)?;
        let plan = plan_for(endpoint, vault)?;
        Ok((plan, vault.load_app_settings()?.logging))
    })
    .await?;
    let (cols, rows) = (cols.max(1), rows.max(1));
    let session_id = Uuid::new_v4();

    match plan {
        Plan::Ssh { config, sftp } => {
            let host = config.host.clone();
            let session = Arc::new(connect_and_ask(config, &on_event, &state).await?);
            let (terminal, mut events) =
                session.open_terminal("xterm-256color", cols, rows).await?;
            if !session.weak_algorithms().is_empty() {
                let _ = on_event.send(TerminalEventDto::WeakCrypto {
                    algorithms: session.weak_algorithms().to_vec(),
                });
            }
            if let Some(exchange) = session.key_exchange() {
                let _ = on_event.send(TerminalEventDto::KeyExchange {
                    algorithm: exchange.algorithm.clone(),
                    post_quantum: exchange.post_quantum,
                });
            }
            let file = Arc::new(TerminalLog::new(host));
            if log.unwrap_or(logging.ssh_auto_log) {
                log_from_start(&app, &logging, &file, &on_event);
            }
            let output = Arc::new(TerminalOutput::new(on_event));
            state.sessions().lock().await.insert(
                session_id,
                SessionEntry {
                    terminal: Some(TabTerminal::Ssh(terminal)),
                    log: Some(Arc::clone(&file)),
                    output: Some(Arc::clone(&output)),
                    display: None,
                    ssh: Some(Arc::clone(&session)),
                    sftp: None,
                },
            );
            let mut unnamed = Some(Arc::clone(&session));
            // The probe runs beside the shell and can only end in "no SFTP".
            let sftp_output = Arc::clone(&output);
            tauri::async_runtime::spawn(async move {
                let supported = match sftp {
                    SftpAccess::On => true,
                    SftpAccess::Off => false,
                    SftpAccess::Auto => session.probe_sftp(SFTP_PROBE_TIMEOUT).await,
                };
                sftp_output
                    .send(TerminalEventDto::SftpSupport { supported })
                    .await;
            });
            tauri::async_runtime::spawn(async move {
                while let Some(event) = events.recv().await {
                    if let Some(id) = unnamed
                        .take()
                        .and_then(|s| s.server_id().map(str::to_owned))
                    {
                        output.send(TerminalEventDto::ServerId { id }).await;
                    }
                    let dto = match event {
                        TerminalEvent::Data(bytes) | TerminalEvent::ExtendedData(bytes) => {
                            if let Some(failed) = log_output(&file, &bytes) {
                                output.send(failed).await;
                            }
                            TerminalEventDto::Data { bytes }
                        }
                        TerminalEvent::ExitStatus(code) => TerminalEventDto::Exit { code },
                        TerminalEvent::Eof => continue,
                        TerminalEvent::Closed => break,
                    };
                    output.send(dto).await;
                }
                if let Err(err) = file.end() {
                    tracing::warn!("ssh session log close failed: {err}");
                }
                output.send(TerminalEventDto::Closed).await;
            });
        }
        Plan::Serial {
            port,
            line,
            log_name,
        } => {
            let (terminal, mut events) = SerialTerminal::open(&port, line).await?;
            let file = Arc::new(TerminalLog::new(log_name));
            if log.unwrap_or(logging.ssh_auto_log) {
                log_from_start(&app, &logging, &file, &on_event);
            }
            let output = Arc::new(TerminalOutput::new(on_event));
            state.sessions().lock().await.insert(
                session_id,
                SessionEntry {
                    terminal: Some(TabTerminal::Serial(terminal)),
                    log: Some(Arc::clone(&file)),
                    output: Some(Arc::clone(&output)),
                    display: None,
                    ssh: None,
                    sftp: None,
                },
            );
            tauri::async_runtime::spawn(async move {
                while let Some(event) = events.recv().await {
                    let dto = match event {
                        SerialEvent::Data(bytes) => {
                            if let Some(failed) = log_output(&file, &bytes) {
                                output.send(failed).await;
                            }
                            TerminalEventDto::Data { bytes }
                        }
                        SerialEvent::Lost(error) => TerminalEventDto::PortLost { error },
                    };
                    output.send(dto).await;
                }
                if let Err(err) = file.end() {
                    tracing::warn!("serial session log close failed: {err}");
                }
                output.send(TerminalEventDto::Closed).await;
            });
        }
    }

    // The window of the tab was closed during the login: nobody would close the session.
    if app.get_webview(webview.label()).is_none() {
        close_session(session_id, &state).await;
        return Err(AppError::SessionNotFound);
    }
    Ok(session_id.to_string())
}

/// The folder of the session logs.
pub(super) fn log_folder(
    app: &tauri::AppHandle,
    logging: &LoggingSettings,
) -> std::io::Result<PathBuf> {
    use tauri::Manager as _;
    let data = app.path().app_data_dir().map_err(std::io::Error::other)?;
    Ok(crate::session_log::log_dir(logging.dir.as_deref(), &data))
}

/// Log a new terminal from its first output on. Without a log it goes on.
fn log_from_start(
    app: &tauri::AppHandle,
    logging: &LoggingSettings,
    log: &TerminalLog,
    on_event: &Channel<TerminalEventDto>,
) {
    match start_log(app, logging, log) {
        Ok(Some(path)) => {
            let _ = on_event.send(TerminalEventDto::LogStarted { path });
        }
        Ok(None) => {}
        Err(err) => {
            tracing::warn!("session log could not be created: {err}");
            let _ = on_event.send(TerminalEventDto::LogError {
                error: err.to_string(),
            });
        }
    }
}

/// Output only, never what is typed. A write error stops logging, not the session;
/// the event tells the tab.
fn log_output(log: &TerminalLog, bytes: &[u8]) -> Option<TerminalEventDto> {
    let err = log.write(bytes).err()?;
    tracing::warn!("session log write failed: {err}");
    Some(TerminalEventDto::LogError {
        error: err.to_string(),
    })
}

async fn close_session(id: Uuid, state: &AppState) {
    let entry = state.sessions().lock().await.remove(&id);
    if let Some(entry) = entry {
        entry.shutdown().await;
    }
}

/// Start logging with the folder and format of the settings. Returns the file,
/// or `None` if the terminal is already closed.
fn start_log(
    app: &tauri::AppHandle,
    logging: &LoggingSettings,
    log: &TerminalLog,
) -> std::io::Result<Option<String>> {
    let dir = log_folder(app, logging)?;
    let path = log.start(&dir, logging.into())?;
    Ok(path.map(|p| p.display().to_string()))
}

/// Switch session logging of one running terminal on or off. Returns the log
/// file while logging is on.
#[tauri::command]
pub async fn terminal_set_log(
    session_id: String,
    enabled: bool,
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> AppResult<Option<String>> {
    let sid = parse_session(&session_id)?;
    let log = state
        .sessions()
        .lock()
        .await
        .get(&sid)
        .and_then(|entry| entry.log.clone())
        .ok_or(AppError::SessionNotFound)?;
    if !enabled {
        log.stop().map_err(|err| AppError::Io(err.to_string()))?;
        return Ok(None);
    }
    let logging = with_vault(state.vault_slot(), |vault| {
        Ok(vault.load_app_settings()?.logging)
    })
    .await?;
    start_log(&app, &logging, &log)
        .map_err(|err| AppError::Io(err.to_string()))?
        .ok_or(AppError::SessionNotFound)
        .map(Some)
}

/// The SSH agents of this computer and their public keys.
#[tauri::command]
pub async fn ssh_agent_keys() -> Vec<AgentInfo> {
    list_agents(None).await
}

/// Pin (or replace) an SSH host key fingerprint after the user confirmed it.
#[tauri::command]
pub async fn ssh_trust_host(
    host: String,
    port: u16,
    fingerprint: String,
    state: State<'_, AppState>,
) -> AppResult<()> {
    with_vault(state.vault_slot(), move |vault| {
        vault.trust_host(&host, port, &fingerprint)?;
        Ok(())
    })
    .await
}

/// Write user keystrokes to the remote side.
#[tauri::command]
pub async fn terminal_write(
    session_id: String,
    data: String,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let terminal = state.terminal(parse_session(&session_id)?).await?;
    terminal.send(data.as_bytes()).await
}

/// Resize the remote terminal.
#[tauri::command]
pub async fn terminal_resize(
    session_id: String,
    cols: u32,
    rows: u32,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let terminal = state.terminal(parse_session(&session_id)?).await?;
    terminal.resize(cols.max(1), rows.max(1)).await
}

/// Close a tab and every resource it owns (terminal, SFTP, SSH).
#[tauri::command]
pub async fn session_close(session_id: String, state: State<'_, AppState>) -> AppResult<()> {
    close_session(parse_session(&session_id)?, &state).await;
    Ok(())
}

/// Stop the output of a terminal whose tab moves to another window. The channel
/// it was opened with gets `held` as its last event.
#[tauri::command]
pub async fn terminal_hold(session_id: String, state: State<'_, AppState>) -> AppResult<()> {
    state.output(parse_session(&session_id)?).await?.hold();
    Ok(())
}

/// Show a running terminal in the calling window; its output goes on where it was held.
#[tauri::command]
pub async fn terminal_attach(
    session_id: String,
    on_event: Channel<TerminalEventDto>,
    state: State<'_, AppState>,
) -> AppResult<()> {
    state
        .output(parse_session(&session_id)?)
        .await?
        .attach(on_event);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{accept_host_key, plan_for, Plan};
    use crate::error::AppError;
    use crate::target::{resolve, TargetDto};
    use rustremote_core::protocol::SshAuthMethod;
    use rustremote_core::{
        Connection, ConnectionTree, Inheritable, Protocol, SerialLine, Settings,
    };
    use rustremote_crypto::SecretString;
    use rustremote_proto_ssh::SshCredentials;
    use rustremote_storage::Vault;

    fn accept(vault: &Vault, fingerprint: &str) -> Result<(), AppError> {
        accept_host_key(vault, "srv".into(), 22, fingerprint.into())
    }

    #[test]
    fn new_host_keys_are_pinned_and_changed_ones_refused() {
        let vault = Vault::open_in_memory().unwrap();
        accept(&vault, "SHA256:one").unwrap();
        assert_eq!(
            vault.known_host("srv", 22).unwrap().as_deref(),
            Some("SHA256:one")
        );
        assert!(matches!(
            accept(&vault, "SHA256:two"),
            Err(AppError::HostKeyChanged { .. })
        ));
        assert_eq!(
            vault.known_host("srv", 22).unwrap().as_deref(),
            Some("SHA256:one")
        );
    }

    #[test]
    fn a_serial_port_needs_no_login() {
        let mut vault = Vault::open_in_memory().unwrap();
        vault.initialize(&SecretString::new("master")).unwrap();
        let line = SerialLine {
            baud: 115_200,
            ..SerialLine::default()
        };
        let mut tree = ConnectionTree::new();
        let conn = Connection {
            host: "COM3".into(),
            settings: Settings {
                protocol: Inheritable::Value(Protocol::Serial),
                serial_line: Inheritable::Value(line),
                ..Settings::default()
            },
            ..Connection::default()
        };
        let id = tree.add_connection(None, "core switch", conn).unwrap();
        vault.save_tree(&tree).unwrap();
        let plan = |target| plan_for(resolve(&vault, target).unwrap(), &vault).unwrap();
        let saved = plan(TargetDto::node(id.to_string()));
        assert!(matches!(saved, Plan::Serial { port, line: l, log_name }
                if port == "COM3" && l == line && log_name == "COM3 core switch"));
        let typed = plan(TargetDto::Adhoc {
            protocol: Protocol::Serial,
            host: "COM4".into(),
            port: None,
            username: None,
            password: None,
            serial_line: None,
        });
        assert!(matches!(typed, Plan::Serial { port, line, log_name }
                if port == "COM4" && line == SerialLine::default() && log_name == "COM4"));
    }

    #[test]
    fn missing_login_parts_are_asked_for() {
        let vault = Vault::open_in_memory().unwrap();
        let code = |username: Option<&str>, password: Option<&str>, auth: SshAuthMethod| {
            let target = TargetDto::Adhoc {
                protocol: Protocol::Ssh,
                host: "192.0.2.1".into(),
                port: None,
                username: username.map(Into::into),
                password: password.map(Into::into),
                serial_line: None,
            };
            let mut endpoint = resolve(&vault, target).unwrap();
            endpoint.ssh_auth = auth;
            plan_for(endpoint, &vault).err()
        };
        let key = || SshAuthMethod::PrivateKey {
            path: "id_ed25519".into(),
        };
        let password = SshAuthMethod::Password;
        assert!(matches!(
            code(None, None, password.clone()),
            Some(AppError::LoginRequired)
        ));
        assert!(matches!(
            code(Some(" "), Some("pw"), password.clone()),
            Some(AppError::UsernameRequired)
        ));
        assert!(matches!(
            code(Some("alice"), None, password.clone()),
            Some(AppError::PasswordRequired)
        ));
        assert!(code(Some("alice"), Some("pw"), password).is_none());
        assert!(matches!(
            code(None, None, key()),
            Some(AppError::UsernameRequired)
        ));
        assert!(code(Some("alice"), None, key()).is_none());
        // The keys of the agent need a user name only.
        assert!(matches!(
            code(None, None, SshAuthMethod::Agent),
            Some(AppError::UsernameRequired)
        ));
        assert!(code(Some("alice"), None, SshAuthMethod::Agent).is_none());
    }

    #[test]
    fn a_stored_password_is_not_sent_when_the_agent_is_to_log_in() {
        let vault = Vault::open_in_memory().unwrap();
        let target = TargetDto::Adhoc {
            protocol: Protocol::Ssh,
            host: "192.0.2.1".into(),
            port: None,
            username: Some("alice".into()),
            password: Some("pw".into()),
            serial_line: None,
        };
        let mut endpoint = resolve(&vault, target).unwrap();
        endpoint.ssh_auth = SshAuthMethod::Agent;
        let Plan::Ssh { config, .. } = plan_for(endpoint, &vault).unwrap() else {
            panic!("an SSH host");
        };
        assert!(matches!(
            config.credentials,
            SshCredentials::Agent { socket: None }
        ));
    }

    #[test]
    fn new_host_keys_can_require_confirmation() {
        let vault = Vault::open_in_memory().unwrap();
        let mut settings = vault.load_app_settings().unwrap();
        settings.security.confirm_new_host_keys = true;
        vault.save_app_settings(settings).unwrap();
        assert!(matches!(
            accept(&vault, "SHA256:one"),
            Err(AppError::HostKeyUnknown { .. })
        ));
        assert_eq!(vault.known_host("srv", 22).unwrap(), None);
    }
}
