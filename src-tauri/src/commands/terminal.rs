//! SSH terminal tabs. Output is streamed over a Tauri [`Channel`].

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use rustremote_core::app_settings::LoggingSettings;
use rustremote_core::protocol::{SftpAccess, SshAuthMethod};
use rustremote_core::Protocol;
use rustremote_proto_ssh::{
    HostKeyPolicy, LoginQuestions, ProtoSshError, SshConnectConfig, SshCredentials, SshSession,
    TerminalEvent,
};
use tauri::ipc::Channel;
use tauri::State;
use tokio::sync::mpsc;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::dto::{LoginPromptDto, TerminalEventDto};
use crate::error::{AppError, AppResult};
use crate::password_prompt::PromptWatch;
use crate::session_log::TerminalLog;
use crate::state::{parse_session, with_vault, AppState, SessionEntry};
use crate::target::{Endpoint, TargetDto, TypedLogin};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const KEEPALIVE: Duration = Duration::from_secs(30);
const SFTP_PROBE_TIMEOUT: Duration = Duration::from_secs(3);

/// Output that is kept back because it could be the start of the password that
/// was just sent goes on after this time.
const HOLD: Duration = Duration::from_millis(100);

/// Of a running terminal: where its stored password is, and whether the
/// terminal asks for one.
pub struct TerminalPrompt {
    /// `None` = the login has no stored password.
    target: Option<TargetDto>,
    host: String,
    port: u16,
    watch: Mutex<PromptWatch>,
}

impl TerminalPrompt {
    fn watch(&self) -> MutexGuard<'_, PromptWatch> {
        self.watch.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Everything needed to start a terminal, resolved from the vault.
enum Plan {
    Ssh {
        config: SshConnectConfig,
        sftp: SftpAccess,
    },
}

fn plan_for(ep: Endpoint, vault: &rustremote_storage::Vault) -> AppResult<Plan> {
    match ep.protocol {
        Protocol::Telnet => Err(AppError::Unsupported("Telnet connections".into())),
        Protocol::Ssh | Protocol::Sftp => {
            if matches!(ep.ssh_auth, SshAuthMethod::Agent) {
                return Err(AppError::Unsupported("SSH agent authentication".into()));
            }
            // A key file may need no passphrase: only a password login asks for one.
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
                SshAuthMethod::Agent => {
                    return Err(AppError::Unsupported("SSH agent authentication".into()))
                }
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
        other => Err(AppError::Unsupported(format!(
            "{other:?} is not a terminal protocol"
        ))),
    }
}

/// Whether `ep` logs in with a password that is also one of the account; the
/// one of a key file opens nothing else.
fn has_password(ep: &Endpoint) -> bool {
    matches!(ep.ssh_auth, SshAuthMethod::Password) && !ep.no_password()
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
    let Plan::Ssh { config, .. } = plan_for(ep, vault)?;
    Ok(config)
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
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> AppResult<String> {
    let (plan, stored, logging) = with_vault(state.vault_slot(), move |vault| {
        let typed = login.as_ref().is_some_and(|login| login.password.is_some());
        let endpoint = crate::target::resolve_with(vault, target.clone(), login)?;
        let stored = (!typed && has_password(&endpoint)).then_some(target);
        let plan = plan_for(endpoint, vault)?;
        Ok((plan, stored, vault.load_app_settings()?.logging))
    })
    .await?;
    let (cols, rows) = (cols.max(1), rows.max(1));
    let session_id = Uuid::new_v4();

    match plan {
        Plan::Ssh { config, sftp } => {
            let host = config.host.clone();
            let prompt = Arc::new(TerminalPrompt {
                target: stored,
                host: config.host.clone(),
                port: config.port,
                watch: Mutex::default(),
            });
            let session = Arc::new(connect_and_ask(config, &on_event, &state).await?);
            let (terminal, mut events) =
                session.open_terminal("xterm-256color", cols, rows).await?;
            if !session.weak_algorithms().is_empty() {
                let _ = on_event.send(TerminalEventDto::WeakCrypto {
                    algorithms: session.weak_algorithms().to_vec(),
                });
            }
            let file = Arc::new(TerminalLog::new(host));
            if log.unwrap_or(logging.ssh_auto_log) {
                match start_log(&app, &logging, &file) {
                    Ok(Some(path)) => {
                        let _ = on_event.send(TerminalEventDto::LogStarted { path });
                    }
                    Ok(None) => {}
                    Err(err) => {
                        tracing::warn!("ssh session log could not be created: {err}");
                        let _ = on_event.send(TerminalEventDto::LogError {
                            error: err.to_string(),
                        });
                    }
                }
            }
            state.sessions().lock().await.insert(
                session_id,
                SessionEntry {
                    terminal: Some(terminal),
                    prompt: Some(Arc::clone(&prompt)),
                    log: Some(Arc::clone(&file)),
                    display: None,
                    ssh: Some(Arc::clone(&session)),
                    sftp: None,
                },
            );
            let mut unnamed = Some(Arc::clone(&session));
            // The probe runs beside the shell and can only end in "no SFTP".
            let sftp_event = on_event.clone();
            tauri::async_runtime::spawn(async move {
                let supported = match sftp {
                    SftpAccess::On => true,
                    SftpAccess::Off => false,
                    SftpAccess::Auto => session.probe_sftp(SFTP_PROBE_TIMEOUT).await,
                };
                let _ = sftp_event.send(TerminalEventDto::SftpSupport { supported });
            });
            tauri::async_runtime::spawn(async move {
                let mut waiting = false;
                loop {
                    let next = if prompt.watch().holds() {
                        tokio::time::timeout(HOLD, events.recv()).await
                    } else {
                        Ok(events.recv().await)
                    };
                    let event = match next {
                        Ok(Some(
                            TerminalEvent::Data(bytes) | TerminalEvent::ExtendedData(bytes),
                        )) => TerminalEvent::Data(prompt.watch().output(bytes, Instant::now())),
                        // Nothing follows.
                        Ok(Some(TerminalEvent::Eof)) | Err(_) => {
                            TerminalEvent::Data(prompt.watch().flush())
                        }
                        Ok(Some(event)) => event,
                        Ok(None) => break,
                    };
                    if let Some(id) = unnamed
                        .take()
                        .and_then(|s| s.server_id().map(str::to_owned))
                    {
                        let _ = on_event.send(TerminalEventDto::ServerId { id });
                    }
                    let dto = match event {
                        TerminalEvent::Data(bytes) if bytes.is_empty() => continue,
                        TerminalEvent::Data(bytes) | TerminalEvent::ExtendedData(bytes) => {
                            // Output only; a write error stops logging, not the session.
                            if let Err(err) = file.write(&bytes) {
                                tracing::warn!("ssh session log write failed: {err}");
                                let _ = on_event.send(TerminalEventDto::LogError {
                                    error: err.to_string(),
                                });
                            }
                            TerminalEventDto::Data { bytes }
                        }
                        TerminalEvent::ExitStatus(code) => TerminalEventDto::Exit { code },
                        TerminalEvent::Eof => continue,
                        TerminalEvent::Closed => break,
                    };
                    if on_event.send(dto).is_err() {
                        break;
                    }
                    let waits = prompt.target.is_some() && prompt.watch().waits();
                    if waits != waiting {
                        waiting = waits;
                        let _ = on_event.send(TerminalEventDto::PasswordPrompt { waiting });
                    }
                }
                if let Err(err) = file.end() {
                    tracing::warn!("ssh session log close failed: {err}");
                }
                let _ = on_event.send(TerminalEventDto::Closed);
            });
        }
    }

    Ok(session_id.to_string())
}

/// Start logging with the folder and format of the settings. Returns the file,
/// or `None` if the terminal is already closed.
fn start_log(
    app: &tauri::AppHandle,
    logging: &LoggingSettings,
    log: &TerminalLog,
) -> std::io::Result<Option<String>> {
    use tauri::Manager as _;
    let data = app.path().app_data_dir().map_err(std::io::Error::other)?;
    let dir = crate::session_log::log_dir(logging.dir.as_deref(), &data);
    let path = log.start(&dir, logging.strip_ansi)?;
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
    Ok(terminal.send(data.as_bytes()).await?)
}

/// Type the stored password of the connection at the password prompt the
/// terminal shows. It is read from the vault now and does not reach the UI.
#[tauri::command]
pub async fn terminal_send_password(
    session_id: String,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let sid = parse_session(&session_id)?;
    let terminal = state.terminal(sid).await?;
    let sessions = state.sessions().lock().await;
    let prompt = sessions.get(&sid).and_then(|entry| entry.prompt.clone());
    drop(sessions);
    let prompt = prompt.ok_or(AppError::SessionNotFound)?;
    let target = prompt.target.clone().ok_or(AppError::NoPasswordPrompt)?;
    let ep = with_vault(state.vault_slot(), move |vault| {
        crate::target::resolve_with(vault, target, None)
    })
    .await?;
    if (&ep.host, ep.port) != (&prompt.host, prompt.port) {
        return Err(AppError::Invalid("the connection was changed".into()));
    }
    let password = ep
        .password
        .as_ref()
        .filter(|_| has_password(&ep))
        .ok_or(AppError::NoPasswordPrompt)?;
    let typed = Zeroizing::new(format!("{}\r", password.as_str()));
    {
        let mut watch = prompt.watch();
        if !watch.waits() {
            return Err(AppError::NoPasswordPrompt);
        }
        watch.sent(password, Instant::now());
    }
    Ok(terminal.send(typed.as_bytes()).await?)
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
    Ok(terminal.resize(cols.max(1), rows.max(1)).await?)
}

/// Close a tab and every resource it owns (terminal, SFTP, SSH).
#[tauri::command]
pub async fn session_close(session_id: String, state: State<'_, AppState>) -> AppResult<()> {
    let sid = parse_session(&session_id)?;
    let entry = state.sessions().lock().await.remove(&sid);
    if let Some(entry) = entry {
        entry.shutdown().await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{accept_host_key, plan_for};
    use crate::error::AppError;
    use crate::target::{resolve, TargetDto};
    use rustremote_core::protocol::SshAuthMethod;
    use rustremote_core::Protocol;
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
    fn missing_login_parts_are_asked_for() {
        let vault = Vault::open_in_memory().unwrap();
        let code = |username: Option<&str>, password: Option<&str>, auth: SshAuthMethod| {
            let target = TargetDto::Adhoc {
                protocol: Protocol::Ssh,
                host: "192.0.2.1".into(),
                port: None,
                username: username.map(Into::into),
                password: password.map(Into::into),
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
