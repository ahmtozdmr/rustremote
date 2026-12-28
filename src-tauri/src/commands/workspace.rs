//! Workspaces: tabs opened together under one name, see [`rustremote_core::workspace`].

use std::collections::HashMap;

use rustremote_core::{ConnectionTree, NodeId, Workspace};
use rustremote_storage::Vault;
use tauri::State;
use uuid::Uuid;

use crate::error::AppResult;
use crate::state::{with_vault, AppState};

/// All workspaces in alphabetical order.
#[tauri::command]
pub async fn workspace_list(state: State<'_, AppState>) -> AppResult<Vec<Workspace>> {
    with_vault(state.vault_slot(), |vault| Ok(vault.workspaces()?)).await
}

/// Add a workspace or replace the one with its id; returns the new list.
#[tauri::command]
pub async fn workspace_save(
    workspace: Workspace,
    state: State<'_, AppState>,
) -> AppResult<Vec<Workspace>> {
    let workspace = workspace.checked()?;
    with_vault(state.vault_slot(), move |vault| {
        let mut list = vault.workspaces()?;
        list.retain(|known| known.id != workspace.id);
        list.push(workspace);
        vault.set_workspaces(list)?;
        Ok(vault.workspaces()?)
    })
    .await
}

/// Delete a workspace; its hosts and open tabs stay. Returns the new list.
#[tauri::command]
pub async fn workspace_delete(id: Uuid, state: State<'_, AppState>) -> AppResult<Vec<Workspace>> {
    with_vault(state.vault_slot(), move |vault| {
        let mut list = vault.workspaces()?;
        list.retain(|known| known.id != id);
        vault.set_workspaces(list)?;
        Ok(vault.workspaces()?)
    })
    .await
}

/// Add the workspaces of a backup for the hosts it brought: everything below
/// `root` is a copy of `from`. A workspace whose name exists here is kept.
pub fn restore(
    vault: &Vault,
    saved: &[Workspace],
    from: &ConnectionTree,
    tree: &ConnectionTree,
    root: NodeId,
) -> AppResult<()> {
    if saved.is_empty() {
        return Ok(());
    }
    let hosts = restored_hosts(from, tree, root)?;
    let mut list = vault.workspaces()?;
    for workspace in saved {
        if list.iter().any(|known| known.name == workspace.name) {
            continue;
        }
        let new = Workspace {
            id: Uuid::new_v4(),
            name: workspace.name.clone(),
            layout: workspace.layout.with_hosts(|id| hosts.get(&id).copied()),
        };
        // Nothing is left when all of its hosts had been deleted before the backup.
        if let Ok(new) = new.checked() {
            list.push(new);
        }
    }
    Ok(vault.set_workspaces(list)?)
}

/// The new host for every host of a backup: everything below `root` is a copy of
/// `from`.
pub(super) fn restored_hosts(
    from: &ConnectionTree,
    tree: &ConnectionTree,
    root: NodeId,
) -> AppResult<HashMap<NodeId, NodeId>> {
    let mut hosts = HashMap::new();
    pair_hosts(from, None, tree, root, &mut hosts)?;
    Ok(hosts)
}

/// The host in `to` for every host in `from`; both have the same shape.
fn pair_hosts(
    from: &ConnectionTree,
    parent: Option<NodeId>,
    to: &ConnectionTree,
    copy: NodeId,
    hosts: &mut HashMap<NodeId, NodeId>,
) -> AppResult<()> {
    for (old, new) in from.children(parent)?.iter().zip(to.children(Some(copy))?) {
        if from.get(*old).is_some_and(|node| node.is_folder()) {
            pair_hosts(from, Some(*old), to, *new, hosts)?;
        } else {
            hosts.insert(*old, *new);
        }
    }
    Ok(())
}
