//! Port forwarding through a saved SSH host, see [`rustremote_proto_ssh::forward`].
//!
//! The UI only names a stored tunnel: where it leads is what the vault has. A
//! tunnel has an SSH connection of its own, so closing a tab does not close it.
//! It listens on `127.0.0.1` only and closes with the vault if a lock closes the
//! sessions.

use std::collections::HashMap;

use rustremote_core::tunnel::{TunnelError, MAX_TUNNELS};
use rustremote_core::{ConnectionTree, NodeId, Tunnel};
use rustremote_proto_ssh::{Forward, ForwardEnd, ForwardPort, ForwardProblem, ForwardState};
use rustremote_storage::Vault;
use serde::Serialize;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager as _, State};
use tokio::sync::watch;
use uuid::Uuid;

use super::terminal::{connect_attended, unattended};
use super::workspace::restored_hosts;
use crate::dto::LoginQuestionDto;
use crate::error::{AppError, AppResult};
use crate::jump::Asking;
use crate::state::{with_vault, AppState};
use crate::target::{resolve_with, TargetDto, TypedLogin};

/// What happens to a tunnel.
#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum TunnelEvent {
    /// The SSH server asks something during the login; `terminal_answer` replies.
    LoginQuestion(LoginQuestionDto),
    /// Something changed while it is open.
    State {
        connections: usize,
        bytes: u64,
        /// Why the last connection failed: `denied` or `unreachable`.
        problem: Option<&'static str>,
    },
    /// The port is closed. `lost`: because the SSH connection ended.
    Closed { lost: bool },
}

impl From<ForwardState> for TunnelEvent {
    fn from(state: ForwardState) -> Self {
        Self::State {
            connections: state.connections,
            bytes: state.bytes,
            problem: state.problem.map(|problem| match problem {
                ForwardProblem::Denied => "denied",
                ForwardProblem::Unreachable => "unreachable",
            }),
        }
    }
}

/// All stored tunnels in alphabetical order.
#[tauri::command]
pub async fn tunnel_list(state: State<'_, AppState>) -> AppResult<Vec<Tunnel>> {
    with_vault(state.vault_slot(), |vault| Ok(vault.tunnels()?)).await
}

/// Add a tunnel or replace the one with its id; returns the new list. An open
/// one goes on as it was opened.
#[tauri::command]
pub async fn tunnel_save(tunnel: Tunnel, state: State<'_, AppState>) -> AppResult<Vec<Tunnel>> {
    let tunnel = tunnel.checked()?;
    with_vault(state.vault_slot(), move |vault| {
        let mut list = vault.tunnels()?;
        list.retain(|known| known.id != tunnel.id);
        if list.len() >= MAX_TUNNELS {
            return Err(TunnelError::TooMany.into());
        }
        list.push(tunnel);
        vault.set_tunnels(list)?;
        Ok(vault.tunnels()?)
    })
    .await
}

/// Close and delete a tunnel. Returns the new list.
#[tauri::command]
pub async fn tunnel_delete(id: Uuid, state: State<'_, AppState>) -> AppResult<Vec<Tunnel>> {
    let list = with_vault(state.vault_slot(), move |vault| {
        let mut list = vault.tunnels()?;
        list.retain(|known| known.id != id);
        vault.set_tunnels(list)?;
        Ok(vault.tunnels()?)
    })
    .await?;
    state.stop_tunnel(id);
    Ok(list)
}

/// Open a stored tunnel. Returns once the port can be used; what follows comes
/// over `on_event`, the last one is [`TunnelEvent::Closed`].
///
/// Asks like a terminal tab: a new or changed host key and a missing login are
/// errors, `login` is what was typed after one.
#[tauri::command]
pub async fn tunnel_open(
    id: Uuid,
    login: Option<TypedLogin>,
    on_event: Channel<TunnelEvent>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let mut stop = state.start_tunnel(id).ok_or(AppError::TunnelOpen)?;
    let opened = tokio::select! {
        opened = open(id, login, &on_event, &state) => opened,
        _ = stop.wait_for(|stop| *stop) => Err(AppError::Cancelled),
    };
    let forward = match opened {
        Ok(forward) => forward,
        Err(err) => {
            state.tunnel_ended(id);
            return Err(err);
        }
    };
    tracing::info!("port forwarding opened");
    tokio::spawn(run(id, forward, stop, on_event, app));
    Ok(())
}

async fn open(
    id: Uuid,
    login: Option<TypedLogin>,
    on_event: &Channel<TunnelEvent>,
    state: &AppState,
) -> AppResult<Forward> {
    let (tunnel, plan) = with_vault(state.vault_slot(), move |vault| {
        let tunnel = vault
            .tunnels()?
            .into_iter()
            .find(|tunnel| tunnel.id == id)
            .ok_or_else(|| AppError::Invalid("unknown tunnel".into()))?;
        let endpoint = resolve_with(vault, TargetDto::node(tunnel.via.to_string()), login)?;
        Ok((tunnel, unattended(endpoint, vault)?))
    })
    .await?;
    let port = ForwardPort::bind(tunnel.local_port).await?;
    let ask = |question| on_event.send(TunnelEvent::LoginQuestion(question)).is_ok();
    let host = plan.reach(Asking::Person, state).await?;
    let session = connect_attended(host, ask, state).await?;
    Ok(port.lead(session, &tunnel.host, tunnel.port).await?)
}

async fn run(
    id: Uuid,
    forward: Forward,
    stop: watch::Receiver<bool>,
    on_event: Channel<TunnelEvent>,
    app: AppHandle,
) {
    let events = on_event.clone();
    let report = move |state: ForwardState| {
        let _ = events.send(state.into());
    };
    // On its own task, so that the place is free again whatever happens in it.
    let end = tokio::spawn(async move { forward.run(stop, report).await }).await;
    app.state::<AppState>().tunnel_ended(id);
    let lost = !matches!(end, Ok(ForwardEnd::Stopped));
    tracing::info!(lost, "port forwarding closed");
    let _ = on_event.send(TunnelEvent::Closed { lost });
}

/// Close a tunnel and its connections; also one that is still being opened.
#[tauri::command]
pub fn tunnel_close(id: Uuid, state: State<'_, AppState>) {
    state.stop_tunnel(id);
}

/// Add the tunnels of a backup for the hosts it brought: everything below `root`
/// is a copy of `from`. What exists here is kept.
pub fn restore(
    vault: &Vault,
    saved: &[Tunnel],
    from: &ConnectionTree,
    tree: &ConnectionTree,
    root: NodeId,
) -> AppResult<()> {
    if saved.is_empty() {
        return Ok(());
    }
    let hosts: HashMap<NodeId, NodeId> = restored_hosts(from, tree, root)?;
    let mut list = vault.tunnels()?;
    for tunnel in saved {
        // Its host had been deleted before the backup.
        let Some(via) = hosts.get(&tunnel.via) else {
            continue;
        };
        let same = |known: &Tunnel| {
            (&known.name, &known.host, known.port, known.local_port)
                == (&tunnel.name, &tunnel.host, tunnel.port, tunnel.local_port)
        };
        if list.len() >= MAX_TUNNELS || list.iter().any(same) {
            continue;
        }
        let new = Tunnel {
            id: Uuid::new_v4(),
            via: *via,
            ..tunnel.clone()
        };
        // Not written by RustRemote.
        if let Ok(new) = new.checked() {
            list.push(new);
        }
    }
    Ok(vault.set_tunnels(list)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_reach_the_ui_with_their_type() {
        let state = ForwardState {
            connections: 2,
            bytes: 10,
            problem: Some(ForwardProblem::Unreachable),
        };
        assert_eq!(
            serde_json::to_value(TunnelEvent::from(state)).unwrap(),
            serde_json::json!({"type": "state", "connections": 2, "bytes": 10, "problem": "unreachable"})
        );
        let question = LoginQuestionDto {
            id: "1".into(),
            title: String::new(),
            text: String::new(),
            prompts: Vec::new(),
        };
        assert_eq!(
            serde_json::to_value(TunnelEvent::LoginQuestion(question)).unwrap(),
            serde_json::json!({"type": "loginQuestion", "id": "1", "title": "", "text": "", "prompts": []})
        );
    }
}
