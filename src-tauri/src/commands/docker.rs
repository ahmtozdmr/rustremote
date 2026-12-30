//! The window with the Docker containers of an SSH host, and what the tabs
//! opened from it need.
//!
//! The window has a connection of its own, so it asks for a login and the
//! server key once and not at every step. The password for `sudo` stays in
//! memory: for the window until it is closed, for a log until its tab is
//! connected, for a shell until its tab is closed.

use std::sync::Arc;
use std::time::Duration;

use rustremote_core::Protocol;
use rustremote_proto_ssh::docker::{Span, LOG_LINES};
use rustremote_proto_ssh::{
    Container, ContainerState, DockerAccess, DockerView, Health, Shell, SshSession, Unit,
};
use serde::{Deserialize, Serialize};
use tauri::State;
use uuid::Uuid;
use zeroize::Zeroizing;

use super::bulk_run::in_time;
use super::terminal::{connect_unattended, unattended};
use crate::error::{AppError, AppResult};
use crate::jump::Asking;
use crate::state::{with_vault, AppState};
use crate::target::{TargetDto, TypedLogin};

/// The server behind an open window.
#[derive(Clone)]
pub struct DockerHost {
    /// The connection of the window.
    pub ssh: Arc<SshSession>,
    /// How Docker is asked there.
    pub access: DockerAccess,
}

/// A shell in a container that has to be ended with its tab.
pub struct DockerShell {
    access: DockerAccess,
    container: String,
    mark: Uuid,
}

impl DockerShell {
    /// End it over the connection of its tab.
    pub async fn end(&self, ssh: &SshSession) {
        ssh.docker_end_shell(&self.access, &self.container, self.mark)
            .await;
    }
}

/// What a tab shows instead of the shell of the host.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockerTab {
    /// Where the password for `sudo` waits, for the first connection only: later
    /// `sudo` asks in the terminal.
    ticket: Option<Uuid>,
    container: String,
    /// `None` shows the log.
    shell: Option<ShellDto>,
    sudo: bool,
    /// Lines of the log to begin with.
    #[serde(default)]
    lines: Option<u32>,
    /// The log with the time of every line.
    #[serde(default)]
    times: bool,
    /// Whether the log goes on with new lines; it does unless told otherwise.
    #[serde(default)]
    live: Option<bool>,
}

/// Shell of an image.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[allow(missing_docs)]
pub enum ShellDto {
    Bash,
    Sh,
}

/// [`DockerTab`], ready to be opened.
pub struct TabPlan {
    /// See [`DockerTab`].
    pub ticket: Option<Uuid>,
    access: DockerAccess,
    container: String,
    /// What the terminal shows.
    pub view: DockerView,
}

impl TabPlan {
    /// Whether `sudo` will ask in the terminal, as its window is closed.
    pub fn asks(&self) -> bool {
        matches!(self.access, DockerAccess::Sudo(None))
    }

    /// Open its terminal.
    pub async fn open(
        &self,
        ssh: &SshSession,
        cols: u32,
        rows: u32,
    ) -> rustremote_proto_ssh::Result<(
        rustremote_proto_ssh::SshTerminal,
        tokio::sync::mpsc::Receiver<rustremote_proto_ssh::TerminalEvent>,
    )> {
        let (container, term) = (&self.container, "xterm-256color");
        ssh.docker_terminal(&self.access, container, &self.view, term, cols, rows)
            .await
    }

    /// What is to be ended with the tab.
    pub fn shell(&self) -> Option<DockerShell> {
        match self.view {
            DockerView::Log { .. } => None,
            DockerView::Shell { mark, .. } => Some(DockerShell {
                access: self.access.clone(),
                container: self.container.clone(),
                mark,
            }),
        }
    }
}

impl DockerTab {
    /// What to open, with the password for `sudo` if it still waits.
    pub fn plan(self, state: &AppState) -> TabPlan {
        let access = if self.sudo {
            let kept = self.ticket.and_then(|ticket| state.docker_ticket(ticket));
            DockerAccess::Sudo(kept)
        } else {
            DockerAccess::Direct
        };
        TabPlan {
            ticket: self.ticket,
            access,
            container: self.container,
            view: match self.shell {
                None => DockerView::Log {
                    lines: self.lines.unwrap_or(LOG_LINES),
                    times: self.times,
                    live: self.live.unwrap_or(true),
                },
                Some(shell) => DockerView::Shell {
                    shell: match shell {
                        ShellDto::Bash => Shell::Bash,
                        ShellDto::Sh => Shell::Sh,
                    },
                    mark: Uuid::new_v4(),
                },
            },
        }
    }
}

/// A container as the window shows it.
#[derive(Debug, Serialize)]
pub struct ContainerDto {
    id: String,
    name: String,
    image: String,
    /// Status in the words of Docker.
    text: String,
    state: &'static str,
    health: Option<&'static str>,
    code: Option<i32>,
    /// How long it has been running, or how long ago it ended.
    span: Option<(u32, &'static str)>,
}

fn span_dto((count, unit): Span) -> (u32, &'static str) {
    let unit = match unit {
        Unit::Second => "second",
        Unit::Minute => "minute",
        Unit::Hour => "hour",
        Unit::Day => "day",
        Unit::Week => "week",
        Unit::Month => "month",
        Unit::Year => "year",
    };
    (count, unit)
}

impl From<Container> for ContainerDto {
    fn from(container: Container) -> Self {
        let status = container.status;
        Self {
            id: container.id,
            name: container.name,
            image: container.image,
            text: container.text,
            state: match status.state {
                ContainerState::Running => "running",
                ContainerState::Paused => "paused",
                ContainerState::Restarting => "restarting",
                ContainerState::Exited => "exited",
                ContainerState::Created => "created",
                ContainerState::Dead => "dead",
                ContainerState::Other => "other",
            },
            health: status.health.map(|health| match health {
                Health::Healthy => "healthy",
                Health::Unhealthy => "unhealthy",
                Health::Starting => "starting",
            }),
            code: status.code,
            span: status.span.map(span_dto),
        }
    }
}

/// Time to say goodbye to a server.
const CLOSE_LIMIT: Duration = Duration::from_secs(2);

/// Connect the window `id`, a number the UI has chosen. Asks nothing of Docker.
#[tauri::command]
pub async fn docker_open(
    id: Uuid,
    target: TargetDto,
    login: Option<TypedLogin>,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let plan = with_vault(state.vault_slot(), move |vault| {
        let mut endpoint = crate::target::resolve_with(vault, target, login)?;
        // The same server and login; only the terminal belongs to SSH alone.
        if endpoint.protocol == Protocol::Sftp {
            endpoint.protocol = Protocol::Ssh;
        }
        unattended(endpoint, vault)
    })
    .await?;
    let host = plan.reach(Asking::Person, &state).await?;
    let ssh = Arc::new(in_time(connect_unattended(host, &state)).await?);
    let access = DockerAccess::Direct;
    if let Some(old) = state
        .add_docker_host(id, DockerHost { ssh, access })
        .await?
    {
        disconnect(old).await;
    }
    Ok(())
}

async fn disconnect(host: DockerHost) {
    let _ = tokio::time::timeout(CLOSE_LIMIT, host.ssh.disconnect()).await;
}

/// The window is closed: its connection and the password for `sudo` go.
#[tauri::command]
pub async fn docker_close(id: Uuid, state: State<'_, AppState>) -> AppResult<()> {
    if let Some(host) = state.take_docker_host(id) {
        disconnect(host).await;
    }
    Ok(())
}

/// The containers of the server.
#[tauri::command]
pub async fn docker_list(id: Uuid, state: State<'_, AppState>) -> AppResult<Vec<ContainerDto>> {
    let host = state.docker_host(id)?;
    containers(&host).await
}

async fn containers(host: &DockerHost) -> AppResult<Vec<ContainerDto>> {
    let list = host.ssh.docker_list(&host.access).await?;
    Ok(list.into_iter().map(ContainerDto::from).collect())
}

/// Ask Docker through `sudo` from now on, if that works. Without a `password` it
/// fails with `sudo_password_needed` where `sudo` wants one.
#[tauri::command]
pub async fn docker_sudo(
    id: Uuid,
    password: Option<String>,
    state: State<'_, AppState>,
) -> AppResult<Vec<ContainerDto>> {
    let mut host = state.docker_host(id)?;
    host.access = DockerAccess::Sudo(password.map(Zeroizing::new));
    let list = containers(&host).await?;
    state.set_docker_access(id, host.access);
    Ok(list)
}

/// Look whether the log or a shell of a container can be shown, and note what the
/// tab for it needs: the window may be closed before the tab connects.
#[tauri::command]
pub async fn docker_prepare(
    id: Uuid,
    container: String,
    shell: bool,
    state: State<'_, AppState>,
) -> AppResult<DockerTab> {
    let host = state.docker_host(id)?;
    let shell = if shell {
        let shell = host.ssh.docker_shell(&host.access, &container).await?;
        Some(match shell {
            Shell::Bash => ShellDto::Bash,
            Shell::Sh => ShellDto::Sh,
        })
    } else {
        host.ssh.docker_check_log(&host.access, &container).await?;
        None
    };
    let sudo = matches!(host.access, DockerAccess::Sudo(_));
    Ok(DockerTab {
        ticket: state.add_docker_ticket(host.access),
        container,
        shell,
        sudo,
        lines: None,
        times: false,
        live: None,
    })
}

/// Restart a container, or `start` one that does not run. The person has agreed.
#[tauri::command]
pub async fn docker_restart(
    id: Uuid,
    container: String,
    start: bool,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let host = state.docker_host(id)?;
    let done = host.ssh.docker_restart(&host.access, &container, start);
    done.await.map_err(AppError::from)
}
