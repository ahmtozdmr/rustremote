//! External tools: the user's own programs, started for a host.

use rustremote_core::external_tool::{ToolError, ToolHost, MAX_TOOLS};
use rustremote_core::ExternalTool;
use rustremote_storage::Vault;
use tauri::State;
use uuid::Uuid;

use crate::commands::tree::{parse_id, probe_address};
use crate::error::{AppError, AppResult};
use crate::launch::launch;
use crate::state::{with_vault, AppState};
use crate::target::{resolve, TargetDto};
use crate::team::full_tree;

/// All external tools in alphabetical order.
#[tauri::command]
pub async fn tool_list(state: State<'_, AppState>) -> AppResult<Vec<ExternalTool>> {
    with_vault(state.vault_slot(), |vault| Ok(vault.external_tools()?)).await
}

/// Add a tool or replace the one with its id; returns the new list.
#[tauri::command]
pub async fn tool_save(
    tool: ExternalTool,
    state: State<'_, AppState>,
) -> AppResult<Vec<ExternalTool>> {
    let tool = tool.checked()?;
    with_vault(state.vault_slot(), move |vault| {
        let mut list = vault.external_tools()?;
        list.retain(|known| known.id != tool.id);
        if list.len() >= MAX_TOOLS {
            return Err(ToolError::TooLong.into());
        }
        list.push(tool);
        vault.set_external_tools(list)?;
        Ok(vault.external_tools()?)
    })
    .await
}

/// Delete a tool; the program itself stays. Returns the new list.
#[tauri::command]
pub async fn tool_delete(id: Uuid, state: State<'_, AppState>) -> AppResult<Vec<ExternalTool>> {
    with_vault(state.vault_slot(), move |vault| {
        let mut list = vault.external_tools()?;
        list.retain(|known| known.id != id);
        vault.set_external_tools(list)?;
        Ok(vault.external_tools()?)
    })
    .await
}

/// Start a stored tool for a host. The UI sends only the id: what runs is what
/// the vault has.
#[tauri::command]
pub async fn tool_run(id: Uuid, target: TargetDto, state: State<'_, AppState>) -> AppResult<()> {
    let (tool, host) = with_vault(state.vault_slot(), move |vault| {
        let tool = vault
            .external_tools()?
            .into_iter()
            .find(|tool| tool.id == id)
            .ok_or_else(|| AppError::Invalid("unknown tool".into()))?;
        Ok((tool, tool_host(vault, target)?))
    })
    .await?;
    start(tool, host).await
}

async fn start(tool: ExternalTool, host: ToolHost) -> AppResult<()> {
    tokio::task::spawn_blocking(move || {
        let command = tool.command(&host, |name| std::env::var(name).ok())?;
        // The arguments may name hosts and users; the log does without them.
        tracing::info!(tool = %tool.name, "external tool started");
        launch(&command, tool.console)
    })
    .await?
}

/// What the variables of a tool stand for.
fn tool_host(vault: &Vault, target: TargetDto) -> AppResult<ToolHost> {
    let name = match &target {
        TargetDto::Node { id, .. } => {
            let id = parse_id(id)?;
            full_tree(vault)?.get(id).map(|node| node.name.clone())
        }
        TargetDto::Adhoc { host, .. } => Some(host.trim().to_owned()),
    };
    // The password that comes with it is dropped here.
    let endpoint = resolve(vault, target)?;
    let (host, port) = probe_address(endpoint.protocol, &endpoint.host, endpoint.port)?;
    Ok(ToolHost {
        host,
        port,
        user: endpoint.username.unwrap_or_default(),
        domain: endpoint.domain.unwrap_or_default(),
        name: name.unwrap_or_default(),
    })
}

/// The tools of a backup that are not here yet, as they would be stored.
pub fn missing(vault: &Vault, saved: &[ExternalTool]) -> AppResult<Vec<ExternalTool>> {
    let known = vault.external_tools()?;
    let mut new: Vec<ExternalTool> = Vec::new();
    for tool in saved {
        // Not written by this version, or not by RustRemote at all.
        let Ok(mut tool) = tool.clone().checked() else {
            continue;
        };
        let mut all = known.iter().chain(&new);
        let same = |one: &ExternalTool| {
            (&one.name, &one.program, &one.args) == (&tool.name, &tool.program, &tool.args)
        };
        if known.len() + new.len() >= MAX_TOOLS || all.clone().any(same) {
            continue;
        }
        if all.any(|one| one.id == tool.id) {
            tool.id = Uuid::new_v4();
        }
        new.push(tool);
    }
    Ok(new)
}

/// Add the tools of a backup. What exists here is kept.
pub fn restore(vault: &Vault, saved: &[ExternalTool]) -> AppResult<()> {
    let new = missing(vault, saved)?;
    if new.is_empty() {
        return Ok(());
    }
    let mut list = vault.external_tools()?;
    list.extend(new);
    Ok(vault.set_external_tools(list)?)
}

#[cfg(test)]
mod tests {
    use rustremote_core::settings::Settings;
    use rustremote_core::{Connection, ConnectionTree, Inheritable, Protocol};
    use rustremote_storage::Vault;

    use super::tool_host;
    use crate::target::TargetDto;

    #[test]
    fn a_host_gives_its_effective_values() {
        let mut vault = Vault::open_in_memory().unwrap();
        let mut tree = ConnectionTree::new();
        let folder = tree.add_folder(None, "site").unwrap();
        tree.get_mut(folder).unwrap().settings_mut().username =
            Inheritable::Value(Some("admin".into()));
        let mut add = |name: &str, host: &str, protocol: Protocol| {
            let connection = Connection {
                host: host.into(),
                settings: Settings {
                    protocol: Inheritable::Value(protocol),
                    ..Settings::default()
                },
                ..Connection::default()
            };
            tree.add_connection(Some(folder), name, connection).unwrap()
        };
        let ssh = add("sw1", "192.0.2.5", Protocol::Ssh);
        let web = add("fw", "https://fw.example.com:8443/login?x=1", Protocol::Web);
        vault.save_tree(&tree).unwrap();

        let of = |id: rustremote_core::NodeId| {
            let host = tool_host(&vault, TargetDto::node(id.to_string())).unwrap();
            (host.host, host.port, host.user, host.name)
        };
        assert_eq!(
            of(ssh),
            ("192.0.2.5".into(), 22, "admin".into(), "sw1".into())
        );
        assert_eq!(
            of(web),
            ("fw.example.com".into(), 8443, "admin".into(), "fw".into())
        );
    }
}
