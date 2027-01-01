//! The window with the services and the journal of a Linux server with systemd,
//! over SSH.
//!
//! The window has a connection of its own, so it asks for a login and the
//! server key once. The password for `sudo` stays in memory until the window is
//! closed or the vault is locked.

use std::sync::Arc;
use std::time::Duration;

use rustremote_core::Protocol;
use rustremote_proto_ssh::services::Access;
use rustremote_proto_ssh::{LogEntry, LogQuery, Service, ServiceAction, SshSession};
use tauri::State;
use uuid::Uuid;
use zeroize::Zeroizing;

use super::bulk_run::in_time;
use super::terminal::{connect_unattended, unattended};
use crate::error::{AppError, AppResult};
use crate::jump::Asking;
use crate::service_log::{self, ServiceRecord};
use crate::state::{with_vault, AppState};
use crate::target::{TargetDto, TypedLogin};

/// The server behind an open window.
#[derive(Clone)]
pub struct LinuxServer {
    /// The connection of the window.
    pub ssh: Arc<SshSession>,
    /// With what right services are started and stopped.
    pub access: Access,
    address: String,
    account: String,
}

/// Time to say goodbye to a server.
const CLOSE_LIMIT: Duration = Duration::from_secs(2);

/// Errors after which the UI asks for `sudo` or its password.
const NEEDS_SUDO: [&str; 3] = ["svc_denied", "sudo_password_needed", "sudo_wrong_password"];

/// Connect the window `id`, a number the UI has chosen.
#[tauri::command]
pub async fn linux_services_open(
    id: Uuid,
    target: TargetDto,
    login: Option<TypedLogin>,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let (plan, address, account) = with_vault(state.vault_slot(), move |vault| {
        let mut endpoint = crate::target::resolve_with(vault, target, login)?;
        // The same server and login; only the terminal belongs to SSH alone.
        if endpoint.protocol == Protocol::Sftp {
            endpoint.protocol = Protocol::Ssh;
        }
        let address = endpoint.host.clone();
        let account = endpoint.username.clone().unwrap_or_default();
        Ok((unattended(endpoint, vault)?, address, account))
    })
    .await?;
    let host = plan.reach(Asking::Person, &state).await?;
    let server = LinuxServer {
        ssh: Arc::new(in_time(connect_unattended(host, &state)).await?),
        access: Access::Direct,
        address,
        account,
    };
    if let Some(old) = state.add_linux_server(id, server).await? {
        disconnect(old).await;
    }
    Ok(())
}

async fn disconnect(server: LinuxServer) {
    let _ = tokio::time::timeout(CLOSE_LIMIT, server.ssh.disconnect()).await;
}

/// The window is closed: its connection and the password for `sudo` go. What
/// systemd was told to do is done all the same.
#[tauri::command]
pub async fn linux_services_close(id: Uuid, state: State<'_, AppState>) -> AppResult<()> {
    if let Some(server) = state.take_linux_server(id) {
        disconnect(server).await;
    }
    Ok(())
}

/// The services of the server.
#[tauri::command]
pub async fn linux_services(id: Uuid, state: State<'_, AppState>) -> AppResult<Vec<Service>> {
    Ok(state.linux_server(id)?.ssh.services().await?)
}

/// Use `sudo` from now on where the login user has no right. Not tried here:
/// `sudo` may allow this user a single command only, which the UI asks again.
#[tauri::command]
pub async fn linux_services_sudo(
    id: Uuid,
    password: Option<String>,
    state: State<'_, AppState>,
) -> AppResult<()> {
    state.linux_server(id)?;
    state.set_linux_access(id, Access::Sudo(password.map(Zeroizing::new)));
    Ok(())
}

/// Start, stop or restart a service. The person has agreed, also that the
/// services `agreed` are stopped with it.
#[tauri::command]
pub async fn linux_service_act(
    id: Uuid,
    name: String,
    action: ServiceAction,
    agreed: Vec<String>,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let server = state.linux_server(id)?;
    let act = server
        .ssh
        .service_act(&server.access, &name, action, &agreed);
    let result = act.await.map_err(AppError::from);
    let problem = result.as_ref().err().map(AppError::code);
    // Asked again with `sudo`; nothing was done yet.
    if problem.is_none_or(|code| !NEEDS_SUDO.contains(&code)) {
        service_log::record(&ServiceRecord {
            system: "linux",
            action: action.verb(),
            service: &name,
            with: &agreed,
            host: &server.address,
            account: &server.account,
            problem,
        });
    }
    result
}

/// The newest entries of the journal, oldest first. Only shown, never stored.
#[tauri::command]
pub async fn linux_journal(
    id: Uuid,
    query: LogQuery,
    state: State<'_, AppState>,
) -> AppResult<Vec<LogEntry>> {
    let server = state.linux_server(id)?;
    Ok(server.ssh.journal(&server.access, &query).await?)
}
