//! SSH terminal tabs. Output is streamed over a Tauri [`Channel`].

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use rustremote_core::app_settings::LoggingSettings;
use rustremote_core::protocol::{SftpAccess, SshAuthMethod};
use rustremote_core::Protocol;
use rustremote_proto_ssh::{
    HostKeyPolicy, ProtoSshError, SshConnectConfig, SshCredentials, SshSession, TerminalEvent,
};
use tauri::ipc::Channel;
use tauri::State;
use uuid::Uuid;

use crate::dto::TerminalEventDto;
use crate::error::{AppError, AppResult};
use crate::session_log::TerminalLog;
use crate::state::{parse_session, with_vault, AppState, SessionEntry};
use crate::target::{Endpoint, TargetDto};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const KEEPALIVE: Duration = Duration::from_secs(30);
const SFTP_PROBE_TIMEOUT: Duration = Duration::from_secs(3);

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
            let username = ep
                .username
                .ok_or(AppError::Invalid("username is required for SSH".into()))?;
            let credentials = match &ep.ssh_auth {
                SshAuthMethod::Password => SshCredentials::Password(
                    ep.password
                        .ok_or(AppError::Invalid("no password stored".into()))?,
                ),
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

/// Decide about the key of a host whose connection was refused because no key
/// (or another one) is pinned: pin it on first use, or tell the UI to ask.
fn accept_host_key(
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
async fn connect_ssh(config: SshConnectConfig, state: &AppState) -> AppResult<SshSession> {
    let mut retry = config.clone();
    match SshSession::connect(config).await {
        Err(ProtoSshError::HostKeyRejected { fingerprint, .. }) => {
            let (host, port, key) = (retry.host.clone(), retry.port, fingerprint.clone());
            with_vault(state.vault_slot(), move |vault| {
                accept_host_key(vault, host, port, key)
            })
            .await?;
            retry.host_key_policy = HostKeyPolicy::PinnedSha256(fingerprint);
            Ok(SshSession::connect(retry).await?)
        }
        other => Ok(other?),
    }
}

/// Connect a terminal tab for a connection node.
///
/// Returns the new session id. SSH host keys are pinned in the vault. The key of a
/// new host is pinned on first use, unless the user chose to confirm new keys; then
/// it fails with `host_key_unknown`. A changed key always fails with
/// `host_key_changed`. The UI asks the user and calls [`ssh_trust_host`].
///
/// `log` is the tab's own choice about session logging; without one the setting
/// decides.
#[tauri::command]
pub async fn terminal_open(
    target: TargetDto,
    cols: u32,
    rows: u32,
    log: Option<bool>,
    on_event: Channel<TerminalEventDto>,
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> AppResult<String> {
    let (plan, logging) = with_vault(state.vault_slot(), move |vault| {
        let plan = plan_for(crate::target::resolve(vault, target)?, vault)?;
        Ok((plan, vault.load_app_settings()?.logging))
    })
    .await?;
    let (cols, rows) = (cols.max(1), rows.max(1));
    let session_id = Uuid::new_v4();

    match plan {
        Plan::Ssh { config, sftp } => {
            let host = config.host.clone();
            let session = Arc::new(connect_ssh(config, &state).await?);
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
                    log: Some(Arc::clone(&file)),
                    display: None,
                    ssh: Some(Arc::clone(&session)),
                    sftp: None,
                },
            );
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
                while let Some(event) = events.recv().await {
                    let dto = match event {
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
    use super::accept_host_key;
    use crate::error::AppError;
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
