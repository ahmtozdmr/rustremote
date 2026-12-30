//! SSH and serial terminal tabs. Output is streamed over a Tauri [`Channel`].

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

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

use super::docker::{DockerTab, TabPlan};
use crate::auto_logs::{self, AutoIndex};
use crate::dto::{LoginPromptDto, LoginQuestionDto, TerminalEventDto};
use crate::error::{AppError, AppResult};
use crate::jump::{Asking, Route, Via};
use crate::password_prompt::PromptWatch;
use crate::session_log::{AutoLog, LogDevice, LogLink, LogWords, TerminalLog};
use crate::state::{parse_session, with_vault, AppState, SessionEntry, TabTerminal};
use crate::target::{Endpoint, TargetDto, TypedLogin};
use crate::terminal_output::TerminalOutput;
use crate::trust::{accept_host_key, Identity};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// How long a job looks for a host behind a jump server.
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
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

/// How to connect to an SSH host: the way there and the login.
pub(super) struct SshPlan {
    pub config: SshConnectConfig,
    pub route: Route,
}

/// An SSH host whose jump servers, if it has any, are connected.
pub(super) struct Reached {
    config: SshConnectConfig,
    via: Option<Via>,
}

impl Reached {
    /// Whether the jump server gets a connection to the host; always true without one.
    pub(super) async fn is_there(&self) -> AppResult<()> {
        let Some(via) = &self.via else { return Ok(()) };
        let host = crate::jump::bare(&self.config.host);
        let reached = via.session.reaches(host, self.config.port, PROBE_TIMEOUT);
        reached.await.map_err(|err| via.explain(err))
    }
}

impl SshPlan {
    /// Connect to the jump servers. A login there has its own time limits, and a
    /// person may be asked, so this does not belong into the time for the host.
    pub(super) async fn reach(self, asking: Asking, state: &AppState) -> AppResult<Reached> {
        let via = self.route.open(asking, state).await?;
        Ok(Reached {
            config: self.config,
            via,
        })
    }
}

/// Everything needed to start a terminal, resolved from the vault.
enum Plan {
    Ssh {
        ssh: SshPlan,
        sftp: SftpAccess,
        /// Name of the saved connection.
        name: Option<String>,
    },
    Serial {
        port: String,
        line: SerialLine,
        /// Name of the saved connection.
        name: Option<String>,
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
            let modern_only = ep.modern_only(vault)?;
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
            let pinned = Identity::SshKey.pinned(vault, &ep.host, ep.port)?;
            let host_key_policy = HostKeyPolicy::PinnedSha256(pinned.unwrap_or_default());
            // An SFTP connection is a request for SFTP in itself.
            let sftp = if ep.protocol == Protocol::Sftp {
                SftpAccess::On
            } else {
                ep.sftp_access
            };
            Ok(Plan::Ssh {
                ssh: SshPlan {
                    config: SshConnectConfig {
                        host: ep.host,
                        port: ep.port,
                        username,
                        credentials,
                        host_key_policy,
                        connect_timeout: CONNECT_TIMEOUT,
                        keepalive_interval: Some(KEEPALIVE),
                        modern_only,
                    },
                    route: ep.route?,
                },
                sftp,
                name: ep.name,
            })
        }
        Protocol::Serial => Ok(Plan::Serial {
            port: ep.host,
            line: ep.serial_line,
            name: ep.name,
        }),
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

/// Connect. A new key is an error that asks for it, or pinned first if the settings say so. The
/// refused first attempt ends before authentication, so no credential is sent
/// to a key that is not pinned.
async fn connect_ssh(
    host: Reached,
    questions: Option<LoginQuestions>,
    state: &AppState,
) -> AppResult<SshSession> {
    let Reached { config, via } = host;
    let mut retry = config.clone();
    match attempt(config, questions.clone(), via.as_ref(), state).await {
        Err(ProtoSshError::HostKeyRejected { fingerprint, .. }) => {
            let (host, port, key) = (retry.host.clone(), retry.port, fingerprint.clone());
            with_vault(state.vault_slot(), move |vault| {
                accept_host_key(vault, host, port, key)
            })
            .await?;
            retry.host_key_policy = HostKeyPolicy::PinnedSha256(fingerprint);
            let again = attempt(retry, questions, via.as_ref(), state).await;
            again.map_err(|err| explain(via.as_ref(), err))
        }
        other => other.map_err(|err| explain(via.as_ref(), err)),
    }
}

/// One connection, through the jump server if there is one.
async fn attempt(
    config: SshConnectConfig,
    questions: Option<LoginQuestions>,
    via: Option<&Via>,
    state: &AppState,
) -> Result<SshSession, ProtoSshError> {
    let through = via.map(|via| Arc::clone(&via.session));
    let result = SshSession::connect_through(config, questions, through).await;
    if let (Err(ProtoSshError::Timeout), Some(via)) = (&result, via) {
        state.jumps().doubt(&via.session).await;
    }
    result
}

fn explain(via: Option<&Via>, err: ProtoSshError) -> AppError {
    match via {
        Some(via) => via.explain(err),
        None => err.into(),
    }
}

/// How to connect to an SSH host without anyone to ask: what a login needs
/// beyond the stored one is an error.
pub(super) fn unattended(ep: Endpoint, vault: &rustremote_storage::Vault) -> AppResult<SshPlan> {
    if ep.protocol != Protocol::Ssh {
        return Err(AppError::Invalid("not an SSH connection".into()));
    }
    match plan_for(ep, vault)? {
        Plan::Ssh { ssh, .. } => Ok(ssh),
        Plan::Serial { .. } => Err(AppError::Invalid("not an SSH connection".into())),
    }
}

/// Connect with the plan of [`unattended`], under the same host key rules as a tab.
pub(super) async fn connect_unattended(host: Reached, state: &AppState) -> AppResult<SshSession> {
    connect_ssh(host, None, state).await
}

/// Connect for something that has no tab, with somebody there to answer.
pub(super) async fn connect_attended(
    host: Reached,
    ask: impl Fn(LoginQuestionDto) -> bool,
    state: &AppState,
) -> AppResult<SshSession> {
    connect_and_ask(host, ask, state).await
}

/// Connect while nobody is there: a host whose key is not known yet is refused
/// like one whose key has changed, before a login is sent.
pub(super) async fn connect_known(host: Reached, state: &AppState) -> AppResult<SshSession> {
    let Reached { config, via } = host;
    let (host, port) = (config.host.clone(), config.port);
    match attempt(config, None, via.as_ref(), state).await {
        Err(ProtoSshError::HostKeyRejected { fingerprint, .. }) => {
            with_vault(state.vault_slot(), move |vault| {
                Err(Identity::SshKey.question(vault, host, port, fingerprint)?)
            })
            .await
        }
        other => other.map_err(|err| explain(via.as_ref(), err)),
    }
}

/// [`connect_ssh`], passing what the server asks during the login to `ask`, which
/// tells whether somebody is there to answer.
async fn connect_and_ask(
    host: Reached,
    ask: impl Fn(LoginQuestionDto) -> bool,
    state: &AppState,
) -> AppResult<SshSession> {
    let (tx, mut questions) = mpsc::channel(1);
    let connect = connect_ssh(host, Some(tx), state);
    tokio::pin!(connect);
    let mut waiting = None;
    let result = loop {
        tokio::select! {
            result = &mut connect => break result,
            Some(question) = questions.recv() => {
                let id = Uuid::new_v4();
                let asked = LoginQuestionDto {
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
                if ask(asked) {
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
/// `username_required` or `password_required`; it is not stored. `docker` opens
/// the log or a shell of a container on that host instead of its own shell.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn terminal_open(
    target: TargetDto,
    cols: u32,
    rows: u32,
    log: Option<bool>,
    login: Option<TypedLogin>,
    docker: Option<DockerTab>,
    on_event: Channel<TerminalEventDto>,
    webview: tauri::Webview,
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> AppResult<String> {
    let docker = docker.map(|tab| tab.plan(&state));
    let (plan, stored, logging, words) = with_vault(state.vault_slot(), move |vault| {
        let typed = login.as_ref().is_some_and(|login| login.password.is_some());
        let endpoint = crate::target::resolve_with(vault, target.clone(), login)?;
        let stored = (!typed && has_password(&endpoint)).then_some(target);
        let plan = plan_for(endpoint, vault)?;
        let settings = vault.load_app_settings()?;
        let words = LogWords::of(settings.general.language.as_deref());
        Ok((plan, stored, settings.logging, words))
    })
    .await?;
    let (cols, rows) = (cols.max(1), rows.max(1));
    let session_id = Uuid::new_v4();

    match plan {
        Plan::Ssh { ssh, sftp, name } => {
            let config = &ssh.config;
            let (host, port) = (config.host.clone(), config.port);
            let username = config.username.clone();
            // In a container nothing but `sudo` asks for the password of the host.
            let stored = stored.filter(|_| docker.as_ref().is_none_or(TabPlan::asks));
            let sftp = if docker.is_some() {
                SftpAccess::Off
            } else {
                sftp
            };
            let prompt = Arc::new(TerminalPrompt {
                target: stored,
                host: config.host.clone(),
                port: config.port,
                watch: Mutex::default(),
            });
            let ask = |question| {
                on_event
                    .send(TerminalEventDto::LoginQuestion(question))
                    .is_ok()
            };
            let ssh = ssh.reach(Asking::Person, &state).await?;
            let session = Arc::new(connect_and_ask(ssh, ask, &state).await?);
            let (terminal, mut events) = match &docker {
                Some(docker) => docker.open(&session, cols, rows).await?,
                None => session.open_terminal("xterm-256color", cols, rows).await?,
            };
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
            let file = Arc::new(TerminalLog::new(LogDevice {
                name,
                host,
                link: LogLink::Ssh {
                    ip: session.peer(),
                    port,
                    username,
                },
                words,
            }));
            if log.unwrap_or(logging.ssh_auto_log) {
                log_from_start(&app, &logging, &file, log.is_none(), &on_event);
            }
            if let Some(ticket) = docker.as_ref().and_then(|docker| docker.ticket) {
                state.drop_docker_ticket(ticket);
            }
            let output = Arc::new(TerminalOutput::new(on_event));
            state
                .add_session(
                    session_id,
                    SessionEntry {
                        terminal: Some(TabTerminal::Ssh(terminal)),
                        prompt: Some(Arc::clone(&prompt)),
                        log: Some(Arc::clone(&file)),
                        output: Some(Arc::clone(&output)),
                        display: None,
                        ssh: Some(Arc::clone(&session)),
                        sftp: None,
                        docker: docker.as_ref().and_then(TabPlan::shell),
                    },
                )
                .await?;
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
            let app = app.clone();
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
                        output.send(TerminalEventDto::ServerId { id }).await;
                    }
                    let dto = match event {
                        TerminalEvent::Data(bytes) if bytes.is_empty() => continue,
                        TerminalEvent::Data(bytes) | TerminalEvent::ExtendedData(bytes) => {
                            if let Some(event) = log_output(&app, &file, &bytes) {
                                output.send(event).await;
                            }
                            TerminalEventDto::Data { bytes }
                        }
                        TerminalEvent::ExitStatus(code) => TerminalEventDto::Exit { code },
                        TerminalEvent::Eof => continue,
                        TerminalEvent::Closed => break,
                    };
                    output.send(dto).await;
                    let waits = prompt.target.is_some() && prompt.watch().waits();
                    if waits != waiting {
                        waiting = waits;
                        output
                            .send(TerminalEventDto::PasswordPrompt { waiting })
                            .await;
                    }
                }
                if let Err(err) = file.end() {
                    tracing::warn!("ssh session log close failed: {err}");
                }
                output.send(TerminalEventDto::Closed).await;
            });
        }
        Plan::Serial { port, line, name } => {
            let (terminal, mut events) = SerialTerminal::open(&port, line).await?;
            let file = Arc::new(TerminalLog::new(LogDevice {
                name,
                host: port,
                link: LogLink::Serial(line),
                words,
            }));
            if log.unwrap_or(logging.ssh_auto_log) {
                log_from_start(&app, &logging, &file, log.is_none(), &on_event);
            }
            let output = Arc::new(TerminalOutput::new(on_event));
            state
                .add_session(
                    session_id,
                    SessionEntry {
                        terminal: Some(TabTerminal::Serial(terminal)),
                        prompt: None,
                        log: Some(Arc::clone(&file)),
                        output: Some(Arc::clone(&output)),
                        display: None,
                        ssh: None,
                        sftp: None,
                        docker: None,
                    },
                )
                .await?;
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                while let Some(event) = events.recv().await {
                    let dto = match event {
                        SerialEvent::Data(bytes) => {
                            if let Some(event) = log_output(&app, &file, &bytes) {
                                output.send(event).await;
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

/// The list of the logs that started by themselves.
pub(super) fn auto_index(app: &tauri::AppHandle) -> std::io::Result<AutoIndex> {
    use tauri::Manager as _;
    let data = app.path().app_data_dir().map_err(std::io::Error::other)?;
    Ok(AutoIndex::new(&data))
}

/// Log a new terminal from its first output on; `auto` if the settings say so and
/// not the tab. Without a log the terminal goes on.
fn log_from_start(
    app: &tauri::AppHandle,
    logging: &LoggingSettings,
    log: &TerminalLog,
    auto: bool,
    on_event: &Channel<TerminalEventDto>,
) {
    match start_log(app, logging, log, auto) {
        Ok(Some(path)) => {
            let _ = on_event.send(TerminalEventDto::LogStarted { path });
            if auto {
                clean_logs(app.clone());
            }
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

/// Output only, never what is typed. A write error stops logging, not the session.
/// The event tells the tab of it, or that the log goes on in a new file.
fn log_output(app: &tauri::AppHandle, log: &TerminalLog, bytes: &[u8]) -> Option<TerminalEventDto> {
    match log.write(bytes) {
        Ok(None) => None,
        Ok(Some(path)) => {
            clean_logs(app.clone());
            Some(TerminalEventDto::LogStarted {
                path: path.display().to_string(),
            })
        }
        Err(err) => {
            tracing::warn!("session log write failed: {err}");
            Some(TerminalEventDto::LogError {
                error: err.to_string(),
            })
        }
    }
}

/// Delete the automatic logs that the settings leave no room for, in the background.
fn clean_logs(app: tauri::AppHandle) {
    use tauri::Manager as _;
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        // A locked vault still knows its settings.
        let logging = with_vault(state.vault_slot(), |vault| {
            Ok(vault.load_app_settings()?.logging)
        })
        .await;
        let cleaned = match logging {
            Ok(logging) => {
                let paths = log_folder(&app, &logging).and_then(|dir| Ok((dir, auto_index(&app)?)));
                tokio::task::spawn_blocking(move || {
                    let (dir, index) = paths?;
                    auto_logs::clean(&dir, &index, (&logging).into())
                })
                .await
                .map_err(std::io::Error::other)
                .and_then(|cleaned| cleaned)
                .map_err(|err| err.to_string())
            }
            Err(err) => Err(err.to_string()),
        };
        match cleaned {
            Ok(done) if done.old_files > 0 => tracing::info!(
                files = done.old_files,
                bytes = done.old_bytes,
                "old automatic session logs deleted"
            ),
            Ok(_) => {}
            Err(err) => tracing::warn!("old session logs could not be deleted: {err}"),
        }
    });
}

async fn close_session(id: Uuid, state: &AppState) {
    let entry = state.sessions().lock().await.remove(&id);
    if let Some(entry) = entry {
        entry.shutdown().await;
    }
}

/// Start logging with the folder and format of the settings, and their limits if
/// it is `auto`. Returns the file, or `None` if the terminal is already closed.
fn start_log(
    app: &tauri::AppHandle,
    logging: &LoggingSettings,
    log: &TerminalLog,
    auto: bool,
) -> std::io::Result<Option<String>> {
    let dir = log_folder(app, logging)?;
    let auto = if auto {
        Some(AutoLog::new(auto_index(app)?, logging))
    } else {
        None
    };
    let path = log.start(&dir, logging.into(), auto)?;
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
    start_log(&app, &logging, &log, false)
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
        Identity::SshKey.pin(vault, &host, port, &fingerprint)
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
    terminal.send(typed.as_bytes()).await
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
    let sid = parse_session(&session_id)?;
    let output = state.output(sid).await?;
    let sessions = state.sessions().lock().await;
    let prompt = sessions.get(&sid).and_then(|entry| entry.prompt.clone());
    drop(sessions);
    // Only changes are reported later; the new window may come in the middle of one.
    if let Some(prompt) = prompt.filter(|prompt| prompt.target.is_some()) {
        let waiting = prompt.watch().waits();
        let _ = on_event.send(TerminalEventDto::PasswordPrompt { waiting });
    }
    output.attach(on_event);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{plan_for, Plan};
    use crate::error::AppError;
    use crate::target::{resolve, TargetDto};
    use rustremote_core::protocol::SshAuthMethod;
    use rustremote_core::{
        Connection, ConnectionTree, Inheritable, Protocol, SerialLine, Settings,
    };
    use rustremote_crypto::SecretString;
    use rustremote_proto_ssh::SshCredentials;
    use rustremote_storage::Vault;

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
        assert!(matches!(saved, Plan::Serial { port, line: l, name }
                if port == "COM3" && l == line && name.as_deref() == Some("core switch")));
        let typed = plan(TargetDto::Adhoc {
            protocol: Protocol::Serial,
            host: "COM4".into(),
            port: None,
            username: None,
            password: None,
            serial_line: None,
        });
        assert!(matches!(typed, Plan::Serial { port, line, name: None }
                if port == "COM4" && line == SerialLine::default()));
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
        let Plan::Ssh { ssh, .. } = plan_for(endpoint, &vault).unwrap() else {
            panic!("an SSH host");
        };
        assert!(matches!(
            ssh.config.credentials,
            SshCredentials::Agent { socket: None }
        ));
    }
}
