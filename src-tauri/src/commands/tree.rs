//! Connection tree CRUD commands.

use std::time::Duration;

use rustremote_core::colors::clean_color;
use rustremote_core::health::HealthStatus;
use rustremote_core::settings::CredentialRef;
use rustremote_core::{Inheritable, NodeId, NodeKind, Protocol};
use rustremote_proto_ssh::health::probe_tcp_port;
use rustremote_storage::Vault;
use tauri::State;
use uuid::Uuid;

use crate::commands::node::OWN_CREDENTIAL_PREFIX;
use crate::commands::web::web_url;
use crate::target::{resolve, TargetDto};

use crate::dto::TreeDto;
use crate::error::{AppError, AppResult};
use crate::state::{with_vault, AppState};

/// Parse a UI node id string.
pub fn parse_id(raw: &str) -> AppResult<NodeId> {
    Uuid::parse_str(raw)
        .map(NodeId)
        .map_err(|_| AppError::Invalid(format!("bad node id `{raw}`")))
}

fn parse_opt(raw: Option<&str>) -> AppResult<Option<NodeId>> {
    raw.map(parse_id).transpose()
}

/// Load the full tree snapshot.
#[tauri::command]
pub async fn tree_load(state: State<'_, AppState>) -> AppResult<TreeDto> {
    with_vault(state.vault_slot(), |vault| {
        let tree = vault.load_tree()?;
        Ok(TreeDto::from_tree(&tree))
    })
    .await
}

/// Create a folder.
#[tauri::command]
pub async fn tree_add_folder(
    parent: Option<String>,
    name: String,
    state: State<'_, AppState>,
) -> AppResult<TreeDto> {
    let parent = parse_opt(parent.as_deref())?;
    let name = name.trim().to_owned();
    if name.is_empty() {
        return Err(AppError::Invalid("folder name is empty".into()));
    }
    with_vault(state.vault_slot(), move |vault| {
        let mut tree = vault.load_tree()?;
        tree.add_folder(parent, name)?;
        vault.save_tree(&tree)?;
        Ok(TreeDto::from_tree(&tree))
    })
    .await
}

/// Rename a node.
#[tauri::command]
pub async fn tree_rename(
    id: String,
    name: String,
    state: State<'_, AppState>,
) -> AppResult<TreeDto> {
    let id = parse_id(&id)?;
    let name = name.trim().to_owned();
    if name.is_empty() {
        return Err(AppError::Invalid("name is empty".into()));
    }
    with_vault(state.vault_slot(), move |vault| {
        let mut tree = vault.load_tree()?;
        tree.rename(id, name)?;
        vault.save_tree(&tree)?;
        Ok(TreeDto::from_tree(&tree))
    })
    .await
}

/// Move a node under another folder (or to the root) at `index`.
#[tauri::command]
pub async fn tree_move(
    id: String,
    parent: Option<String>,
    index: Option<usize>,
    state: State<'_, AppState>,
) -> AppResult<TreeDto> {
    let id = parse_id(&id)?;
    let parent = parse_opt(parent.as_deref())?;
    with_vault(state.vault_slot(), move |vault| {
        let mut tree = vault.load_tree()?;
        tree.move_node(id, parent, index)?;
        vault.save_tree(&tree)?;
        Ok(TreeDto::from_tree(&tree))
    })
    .await
}

/// Remove a node (and its subtree), deleting owned credentials.
#[tauri::command]
pub async fn tree_remove(id: String, state: State<'_, AppState>) -> AppResult<TreeDto> {
    let id = parse_id(&id)?;
    with_vault(state.vault_slot(), move |vault| {
        let mut tree = vault.load_tree()?;
        let removed = tree.remove(id)?;
        vault.save_tree(&tree)?;
        for node in removed {
            if let Inheritable::Value(Some(cref)) = &node.settings().credential {
                if cref
                    .0
                    .starts_with(crate::commands::node::OWN_CREDENTIAL_PREFIX)
                {
                    vault.delete_credential(cref)?;
                }
            }
        }
        Ok(TreeDto::from_tree(&tree))
    })
    .await
}

/// Result of [`tree_duplicate`].
#[derive(Debug, serde::Serialize)]
pub struct Duplicated {
    /// Refreshed tree.
    pub tree: TreeDto,
    /// Id of the new top-level copy.
    pub id: String,
}

/// Deep-copy a node (`Kopya - <name>`) right after the original.
///
/// Node-owned passwords are copied into fresh vault entries so deleting the
/// copy never removes the original's credential.
#[tauri::command]
pub async fn tree_duplicate(id: String, state: State<'_, AppState>) -> AppResult<Duplicated> {
    let id = parse_id(&id)?;
    with_vault(state.vault_slot(), move |vault| {
        let copy = duplicate_with_credentials(vault, id)?;
        Ok(Duplicated {
            tree: TreeDto::from_tree(&vault.load_tree()?),
            id: copy.to_string(),
        })
    })
    .await
}

fn duplicate_with_credentials(vault: &mut Vault, id: NodeId) -> AppResult<NodeId> {
    let mut tree = vault.load_tree()?;
    let (copy, pairs) = tree.duplicate_node(id)?;
    for (_, new_id) in pairs {
        let Some(node) = tree.get_mut(new_id) else {
            continue;
        };
        let settings = node.settings_mut();
        let Inheritable::Value(Some(cref)) = &settings.credential else {
            continue;
        };
        if !cref.0.starts_with(OWN_CREDENTIAL_PREFIX) {
            continue;
        }
        settings.credential = match vault.get_credential(cref)? {
            Some(secret) => {
                let own = CredentialRef(format!("{OWN_CREDENTIAL_PREFIX}{}", Uuid::new_v4()));
                vault.put_credential(&own, &secret)?;
                Inheritable::Value(Some(own))
            }
            // Dangling reference on the original: do not share it.
            None => Inheritable::Inherit,
        };
    }
    vault.save_tree(&tree)?;
    Ok(copy)
}

/// Persist a folder's expanded/collapsed state.
#[tauri::command]
pub async fn tree_set_expanded(
    id: String,
    expanded: bool,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let id = parse_id(&id)?;
    with_vault(state.vault_slot(), move |vault| {
        let mut tree = vault.load_tree()?;
        tree.set_expanded(id, expanded)?;
        vault.save_tree(&tree)?;
        Ok(())
    })
    .await
}

/// Add a node to (or remove it from) the Favorites section.
#[tauri::command]
pub async fn node_set_favorite(
    id: String,
    favorite: bool,
    state: State<'_, AppState>,
) -> AppResult<TreeDto> {
    let id = parse_id(&id)?;
    with_vault(state.vault_slot(), move |vault| {
        let mut tree = vault.load_tree()?;
        let node = tree
            .get_mut(id)
            .ok_or_else(|| AppError::Invalid(format!("unknown node `{id}`")))?;
        node.is_favorite = favorite;
        vault.save_tree(&tree)?;
        Ok(TreeDto::from_tree(&tree))
    })
    .await
}

/// Mark a folder or host with a colour; hosts take over the one of their folder.
#[tauri::command]
pub async fn node_set_color(
    id: String,
    mut color: Inheritable<Option<String>>,
    state: State<'_, AppState>,
) -> AppResult<TreeDto> {
    let id = parse_id(&id)?;
    clean_color(&mut color);
    with_vault(state.vault_slot(), move |vault| {
        let mut tree = vault.load_tree()?;
        let node = tree
            .get_mut(id)
            .ok_or_else(|| AppError::Invalid(format!("unknown node `{id}`")))?;
        node.settings_mut().color = color;
        vault.save_tree(&tree)?;
        Ok(TreeDto::from_tree(&tree))
    })
    .await
}

/// One entry of the recent-connections list.
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentEntry {
    /// Connection node id.
    pub node_id: String,
    /// Unix time of the last successful connect, in milliseconds.
    pub connected_at: i64,
}

/// Recently connected nodes, newest first (at most 10, deleted ones left out).
#[tauri::command]
pub async fn recent_list(state: State<'_, AppState>) -> AppResult<Vec<RecentEntry>> {
    with_vault(state.vault_slot(), |vault| {
        Ok(vault
            .recent_connections()?
            .into_iter()
            .map(|(id, at)| RecentEntry {
                node_id: id.to_string(),
                connected_at: at,
            })
            .collect())
    })
    .await
}

/// Record a successful connection; returns the updated list.
#[tauri::command]
pub async fn recent_record(id: String, state: State<'_, AppState>) -> AppResult<Vec<RecentEntry>> {
    let id = parse_id(&id)?;
    with_vault(state.vault_slot(), move |vault| {
        vault.record_recent(id)?;
        Ok(vault
            .recent_connections()?
            .into_iter()
            .map(|(id, at)| RecentEntry {
                node_id: id.to_string(),
                connected_at: at,
            })
            .collect())
    })
    .await
}

/// Result of [`node_ping`].
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PingResult {
    /// Probed host.
    pub host: String,
    /// Probed TCP port.
    pub port: u16,
    /// Whether the port accepted a connection.
    pub up: bool,
    /// Connect latency when up.
    pub latency_ms: Option<u32>,
    /// Failure reason when down.
    pub reason: Option<String>,
}

const PING_TIMEOUT: Duration = Duration::from_secs(3);

/// TCP reachability check of a connection's service port (ICMP needs admin rights).
#[tauri::command]
pub async fn node_ping(id: String, state: State<'_, AppState>) -> AppResult<PingResult> {
    let ep = with_vault(state.vault_slot(), move |vault| {
        resolve(vault, TargetDto::Node { id })
    })
    .await?;
    let (host, port) = probe_address(ep.protocol, &ep.host, ep.port)?;
    let report = probe_tcp_port(NodeId::new(), &host, port, PING_TIMEOUT).await;
    let (up, latency_ms, reason) = match report.status {
        HealthStatus::Up { latency_ms } => (true, Some(latency_ms), None),
        HealthStatus::Down { reason } => (false, None, Some(reason)),
        HealthStatus::Unknown => (false, None, None),
    };
    Ok(PingResult {
        host,
        port,
        up,
        latency_ms,
        reason,
    })
}

/// Host and TCP port to probe for a connection (web URLs use their own port).
fn probe_address(protocol: Protocol, host: &str, port: u16) -> AppResult<(String, u16)> {
    if protocol == Protocol::Web {
        let url = web_url(host, port)?;
        let host = url
            .host_str()
            .ok_or_else(|| AppError::Invalid("URL has no host".into()))?
            .trim_matches(|c| c == '[' || c == ']')
            .to_owned();
        Ok((host, url.port_or_known_default().unwrap_or(port)))
    } else {
        Ok((host.to_owned(), port))
    }
}

/// One entry of [`probe_nodes_batch`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostStatus {
    /// Tree node id.
    pub node_id: String,
    /// The service port accepted a TCP connection.
    pub online: bool,
    /// Connect latency when online.
    pub latency_ms: Option<u64>,
}

/// At most this many probes run at once.
const BATCH_CONCURRENCY: usize = 15;
/// Per-host connect timeout for batch probes.
const BATCH_TIMEOUT: Duration = Duration::from_millis(1500);
/// Upper bound of hosts per batch call.
const BATCH_MAX: usize = 1000;

/// Probe `(node_id, host, port)` targets concurrently (bounded by a semaphore).
async fn probe_batch(
    targets: Vec<(String, String, u16)>,
    concurrency: usize,
    timeout: Duration,
) -> Vec<HostStatus> {
    let semaphore = std::sync::Arc::new(tokio::sync::Semaphore::new(concurrency.max(1)));
    let mut tasks = tokio::task::JoinSet::new();
    for (index, (node_id, host, port)) in targets.into_iter().enumerate() {
        let semaphore = semaphore.clone();
        tasks.spawn(async move {
            let _permit = semaphore.acquire_owned().await.ok();
            let report = probe_tcp_port(NodeId::new(), &host, port, timeout).await;
            let (online, latency_ms) = match report.status {
                HealthStatus::Up { latency_ms } => (true, Some(u64::from(latency_ms))),
                _ => (false, None),
            };
            (
                index,
                HostStatus {
                    node_id,
                    online,
                    latency_ms,
                },
            )
        });
    }
    let mut results = Vec::with_capacity(tasks.len());
    while let Some(joined) = tasks.join_next().await {
        if let Ok(entry) = joined {
            results.push(entry);
        }
    }
    results.sort_by_key(|(index, _)| *index);
    results.into_iter().map(|(_, status)| status).collect()
}

/// TCP-probe many connections at once (max 15 in parallel, 1.5 s timeout each).
/// Folders and unknown ids are skipped. Refused while the vault is locked.
#[tauri::command]
pub async fn probe_nodes_batch(
    ids: Vec<String>,
    state: State<'_, AppState>,
) -> AppResult<Vec<HostStatus>> {
    let targets = with_vault(state.vault_slot(), move |vault| {
        if !vault.is_unlocked() {
            return Err(AppError::Invalid("vault is locked".into()));
        }
        let tree = vault.load_tree()?;
        let mut targets = Vec::new();
        for raw in ids.iter().take(BATCH_MAX) {
            let Ok(id) = parse_id(raw) else { continue };
            let Some(node) = tree.get(id) else { continue };
            let NodeKind::Connection(conn) = &node.kind else {
                continue;
            };
            if conn.host.trim().is_empty() {
                continue;
            }
            let resolved = tree.resolve_settings(id)?;
            let port = conn.effective_port(resolved.protocol);
            if let Ok((host, port)) = probe_address(resolved.protocol, &conn.host, port) {
                targets.push((raw.clone(), host, port));
            }
        }
        Ok(targets)
    })
    .await?;
    Ok(probe_batch(targets, BATCH_CONCURRENCY, BATCH_TIMEOUT).await)
}

/// Result of [`probe_endpoint`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EndpointStatus {
    /// The service port accepted a TCP connection.
    pub online: bool,
    /// Connect latency when online.
    pub latency_ms: Option<u32>,
}

/// TCP connect time of the active tab's host (saved or ad hoc; no credentials needed).
#[tauri::command]
pub async fn probe_endpoint(
    protocol: Protocol,
    host: String,
    port: Option<u16>,
) -> AppResult<EndpointStatus> {
    let port = port.unwrap_or_else(|| protocol.default_port());
    let (host, port) = probe_address(protocol, host.trim(), port)?;
    if host.is_empty() {
        return Err(AppError::Invalid("host is required".into()));
    }
    let report = probe_tcp_port(NodeId::new(), &host, port, BATCH_TIMEOUT).await;
    Ok(match report.status {
        HealthStatus::Up { latency_ms } => EndpointStatus {
            online: true,
            latency_ms: Some(latency_ms),
        },
        _ => EndpointStatus {
            online: false,
            latency_ms: None,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustremote_core::{Connection, ConnectionTree, Settings};
    use rustremote_crypto::SecretString;

    #[test]
    fn duplicate_copies_owned_credentials_into_new_entries() {
        let mut vault = Vault::open_in_memory().unwrap();
        vault.initialize(&SecretString::new("master")).unwrap();
        let own = CredentialRef(format!("{OWN_CREDENTIAL_PREFIX}orig"));
        vault
            .put_credential(&own, &SecretString::new("s3cret"))
            .unwrap();
        let mut tree = ConnectionTree::new();
        let f = tree.add_folder(None, "Prod").unwrap();
        let c = tree
            .add_connection(
                Some(f),
                "web",
                Connection {
                    host: "10.0.0.1".into(),
                    settings: Settings {
                        credential: Inheritable::Value(Some(own.clone())),
                        ..Settings::default()
                    },
                    ..Connection::default()
                },
            )
            .unwrap();
        vault.save_tree(&tree).unwrap();

        let copy = duplicate_with_credentials(&mut vault, f).unwrap();
        let tree = vault.load_tree().unwrap();
        let copied = tree.children(Some(copy)).unwrap()[0];
        let Inheritable::Value(Some(new_ref)) = &tree.get(copied).unwrap().settings().credential
        else {
            panic!("copy lost its credential");
        };
        assert_ne!(new_ref, &own);
        assert_eq!(
            vault.get_credential(new_ref).unwrap().unwrap().expose(),
            "s3cret"
        );
        // Original keeps its own entry.
        assert_eq!(
            tree.get(c).unwrap().settings().credential,
            Inheritable::Value(Some(own))
        );
    }

    #[tokio::test]
    async fn batch_probe_reports_open_and_closed_ports_in_order() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let open = listener.local_addr().unwrap().port();
        let closed = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let accept = tokio::spawn(async move {
            loop {
                if listener.accept().await.is_err() {
                    break;
                }
            }
        });
        let mut targets = Vec::new();
        for i in 0..20 {
            let port = if i % 2 == 0 { open } else { closed };
            targets.push((format!("n{i}"), "127.0.0.1".to_owned(), port));
        }
        let results = probe_batch(targets, 3, Duration::from_millis(1500)).await;
        accept.abort();
        assert_eq!(results.len(), 20);
        for (i, r) in results.iter().enumerate() {
            assert_eq!(r.node_id, format!("n{i}"));
            assert_eq!(r.online, i % 2 == 0, "{r:?}");
            assert_eq!(r.latency_ms.is_some(), r.online);
        }
    }

    #[test]
    fn web_nodes_probe_their_url_port() {
        assert_eq!(
            probe_address(Protocol::Web, "https://fw.example.com:8443/login", 443).unwrap(),
            ("fw.example.com".to_owned(), 8443)
        );
        assert_eq!(
            probe_address(Protocol::Ssh, "10.0.0.1", 22).unwrap(),
            ("10.0.0.1".to_owned(), 22)
        );
    }
}
