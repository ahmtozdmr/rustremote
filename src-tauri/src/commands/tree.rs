//! Connection tree CRUD commands.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Duration;

use rustremote_core::colors::clean_color;
use rustremote_core::protocol::RdpMode;
use rustremote_core::settings::CredentialRef;
use rustremote_core::{Inheritable, NodeId, NodeKind, Protocol};
use rustremote_proto_ssh::adapter::{way_to, Adapter, AdapterKind, Way};
use rustremote_proto_ssh::networks::{networks_of, Admission, Network, Networks};
use rustremote_proto_ssh::{check_host, Reach};
use rustremote_storage::deleted_nodes::KEEP_DAYS;
use rustremote_storage::vault::MAX_RECENT;
use rustremote_storage::Vault;
use tauri::ipc::Channel;
use tauri::State;
use tokio::sync::{watch, Semaphore};
use tokio::time::Instant;
use uuid::Uuid;

use crate::commands::node::OWN_CREDENTIAL_PREFIX;
use crate::commands::web::web_url;
use crate::team::{full_tree, Prefs};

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

/// Result of [`tree_remove`].
#[derive(Debug, serde::Serialize)]
pub struct Removed {
    /// Refreshed tree.
    pub tree: TreeDto,
    /// Entry in the list of deleted hosts, to undo it.
    pub deleted: Uuid,
}

/// Remove a node with its subtree and own passwords. It can be restored for
/// some time, see [`deleted_list`].
#[tauri::command]
pub async fn tree_remove(id: String, state: State<'_, AppState>) -> AppResult<Removed> {
    let id = parse_id(&id)?;
    with_vault(state.vault_slot(), move |vault| {
        let deleted = vault.delete_node(id)?;
        Ok(Removed {
            tree: TreeDto::from_tree(&vault.load_tree()?),
            deleted,
        })
    })
    .await
}

/// A deleted host or folder for the UI.
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeletedDto {
    id: Uuid,
    name: String,
    is_folder: bool,
    /// Address of a host.
    host: String,
    /// Name and address of the hosts in a folder.
    hosts: Vec<(String, String)>,
    /// Folders it was in, from the top.
    folders: Vec<String>,
    /// Unix time in milliseconds.
    deleted_at: i64,
    /// When it goes for good, in the same way.
    ends_at: i64,
    /// Its folder is still there.
    has_place: bool,
    /// The entry its folder was deleted with.
    folder_entry: Option<Uuid>,
}

/// Deleted hosts and folders that can still be restored, the newest first.
#[tauri::command]
pub async fn deleted_list(state: State<'_, AppState>) -> AppResult<Vec<DeletedDto>> {
    with_vault(state.vault_slot(), |vault| {
        let list = vault.deleted_nodes()?.into_iter().map(|one| DeletedDto {
            id: one.id,
            is_folder: one.node.is_folder(),
            host: match one.node.kind {
                NodeKind::Connection(host) => host.host,
                NodeKind::Folder(_) => String::new(),
            },
            name: one.node.name,
            hosts: one.hosts,
            folders: one.folders,
            deleted_at: one.deleted_at * 1000,
            ends_at: (one.deleted_at + KEEP_DAYS * 24 * 60 * 60) * 1000,
            has_place: one.has_place,
            folder_entry: one.folder_entry,
        });
        Ok(list.collect())
    })
    .await
}

/// Result of [`deleted_restore`].
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Restored {
    /// Refreshed tree.
    pub tree: TreeDto,
    /// Id of the host or folder in it.
    pub id: String,
    /// It is in the folder it was in.
    pub in_place: bool,
}

/// Put a deleted host or folder back.
#[tauri::command]
pub async fn deleted_restore(id: Uuid, state: State<'_, AppState>) -> AppResult<Restored> {
    with_vault(state.vault_slot(), move |vault| {
        let back = vault.restore_node(id)?;
        Ok(Restored {
            tree: TreeDto::from_tree(&vault.load_tree()?),
            id: back.node.to_string(),
            in_place: back.in_place,
        })
    })
    .await
}

/// Delete these entries for good.
#[tauri::command]
pub async fn deleted_forget(ids: Vec<Uuid>, state: State<'_, AppState>) -> AppResult<()> {
    with_vault(state.vault_slot(), move |vault| {
        Ok(vault.forget_deleted(&ids)?)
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
    ids: Vec<String>,
    expanded: bool,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let ids = ids
        .iter()
        .map(|id| parse_id(id))
        .collect::<AppResult<Vec<_>>>()?;
    with_vault(state.vault_slot(), move |vault| {
        Ok(vault.set_expanded(&ids, expanded)?)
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

/// Replace the tags set on a folder or host itself.
#[tauri::command]
pub async fn node_set_tags(
    id: String,
    tags: Vec<String>,
    state: State<'_, AppState>,
) -> AppResult<TreeDto> {
    let id = parse_id(&id)?;
    with_vault(state.vault_slot(), move |vault| {
        let mut tree = vault.load_tree()?;
        tree.set_tags(id, tags)?;
        vault.save_tree(&tree)?;
        Ok(TreeDto::from_tree(&tree))
    })
    .await
}

/// Make `mode` the host's own RDP mode; its folder and other hosts keep theirs.
/// Returns `None` when the host already opens that way.
#[tauri::command]
pub async fn node_set_rdp_mode(
    id: String,
    mode: RdpMode,
    state: State<'_, AppState>,
) -> AppResult<Option<TreeDto>> {
    let id = parse_id(&id)?;
    with_vault(state.vault_slot(), move |vault| {
        set_rdp_mode(vault, id, mode)
    })
    .await
}

fn set_rdp_mode(vault: &mut Vault, id: NodeId, mode: RdpMode) -> AppResult<Option<TreeDto>> {
    let mut tree = vault.load_tree()?;
    if tree.resolve_settings(id)?.rdp_mode == mode {
        return Ok(None);
    }
    let node = tree
        .get_mut(id)
        .ok_or_else(|| AppError::Invalid(format!("unknown node `{id}`")))?;
    node.settings_mut().rdp_mode = Inheritable::Value(mode);
    vault.save_tree(&tree)?;
    Ok(Some(TreeDto::from_tree(&tree)))
}

/// Turn NLA off for this host only, after the person has connected without it and
/// wants to keep that. Returns `None` when it is off already.
#[tauri::command]
pub async fn node_set_without_nla(
    id: String,
    state: State<'_, AppState>,
) -> AppResult<Option<TreeDto>> {
    let id = parse_id(&id)?;
    with_vault(state.vault_slot(), move |vault| set_without_nla(vault, id)).await
}

fn set_without_nla(vault: &mut Vault, id: NodeId) -> AppResult<Option<TreeDto>> {
    let mut tree = vault.load_tree()?;
    if tree.resolve_settings(id)?.rdp_no_nla {
        return Ok(None);
    }
    let node = tree
        .get_mut(id)
        .ok_or_else(|| AppError::Invalid(format!("unknown node `{id}`")))?;
    node.settings_mut().rdp_no_nla = Inheritable::Value(true);
    vault.save_tree(&tree)?;
    Ok(Some(TreeDto::from_tree(&tree)))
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

/// Personal and team hosts, newest first.
fn recent(vault: &Vault) -> AppResult<Vec<RecentEntry>> {
    let mut found: Vec<(NodeId, i64)> = vault.recent_connections()?;
    let tree = full_tree(vault)?;
    let of_team = Prefs::load(vault)?.recent;
    found.extend(
        of_team
            .into_iter()
            .map(|(id, at)| (NodeId(id), at))
            .filter(|(id, _)| tree.team_host(*id).is_some()),
    );
    found.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
    found.truncate(MAX_RECENT);
    Ok(found
        .into_iter()
        .map(|(id, at)| RecentEntry {
            node_id: id.to_string(),
            connected_at: at,
        })
        .collect())
}

/// Recently connected nodes, newest first (at most 10, deleted ones left out).
#[tauri::command]
pub async fn recent_list(state: State<'_, AppState>) -> AppResult<Vec<RecentEntry>> {
    with_vault(state.vault_slot(), |vault| recent(vault)).await
}

/// Record a successful connection; returns the updated list.
#[tauri::command]
pub async fn recent_record(id: String, state: State<'_, AppState>) -> AppResult<Vec<RecentEntry>> {
    let id = parse_id(&id)?;
    with_vault(state.vault_slot(), move |vault| {
        let tree = full_tree(vault)?;
        if tree.team_host(id).is_some() {
            let now = jiff::Timestamp::now();
            Prefs::connected(vault, id, now.as_millisecond())?;
            crate::team::usage::note(vault, &tree, id, now.as_second())?;
        } else {
            vault.record_recent(id)?;
        }
        recent(vault)
    })
    .await
}

/// Why a host's dot has its colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReachState {
    /// The service port accepted a connection.
    Online,
    /// The device is on, but refused the connection.
    PortClosed,
    /// The device answers ping, but not on the service port.
    PortSilent,
    /// Nothing answered.
    NoReply,
    /// The host name has no address.
    NameNotFound,
    /// Not asked, because nothing in its network answers.
    NetworkSilent,
}

fn reach_state(reach: Reach) -> (ReachState, Option<u32>) {
    match reach {
        Reach::Online { latency_ms } => (ReachState::Online, Some(latency_ms)),
        Reach::PortClosed => (ReachState::PortClosed, None),
        Reach::PortSilent => (ReachState::PortSilent, None),
        Reach::NoReply => (ReachState::NoReply, None),
        Reach::NameNotFound => (ReachState::NameNotFound, None),
    }
}

/// Host and TCP port to probe for a connection (web URLs use their own port).
pub(super) fn probe_address(protocol: Protocol, host: &str, port: u16) -> AppResult<(String, u16)> {
    if !protocol.on_network() {
        return Err(AppError::Invalid("a serial port has no address".into()));
    }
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

/// One result of [`probe_nodes_batch`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostStatus {
    /// Tree node id.
    pub node_id: String,
    /// What the check found.
    pub state: ReachState,
    /// Connect latency when online.
    pub latency_ms: Option<u32>,
}

/// Hosts checked at the same time, over all running batches.
static CHECK_SLOTS: Semaphore = Semaphore::const_new(64);
/// A long batch leaves slots free for the hosts on screen.
const LONG_BATCH: usize = 200;
const LONG_BATCH_AT_ONCE: usize = 48;
/// Upper bound of hosts per batch call.
const BATCH_MAX: usize = 50_000;
/// What earlier checks found out about the networks.
static NETWORKS: LazyLock<Mutex<Networks>> = LazyLock::new(Mutex::default);
/// Counts the calls of [`probe_stop`]; a batch ends when it changes.
static STOPS: LazyLock<watch::Sender<u64>> = LazyLock::new(|| watch::Sender::new(0));

/// A host to check.
struct Probe {
    node_id: String,
    host: String,
    port: u16,
}

fn with_networks<T>(use_it: impl FnOnce(&mut Networks) -> T) -> T {
    use_it(&mut NETWORKS.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Hosts of a batch that wait for their check, by network. A network that has
/// to wait for its first answers does not hold up the others.
struct Queue(Vec<(Vec<Network>, VecDeque<Probe>)>);

impl Queue {
    fn new(probes: Vec<Probe>) -> Self {
        let mut places: HashMap<Vec<Network>, usize> = HashMap::new();
        let mut groups: Vec<(Vec<Network>, VecDeque<Probe>)> = Vec::new();
        for probe in probes {
            let networks = networks_of(&probe.host);
            let place = *places.entry(networks.clone()).or_insert(groups.len());
            if place == groups.len() {
                groups.push((networks, VecDeque::new()));
            }
            groups[place].1.push_back(probe);
        }
        Self(groups)
    }

    /// The next host to ask. Hosts of silent networks go to `skipped`.
    fn next(&mut self, now: Instant, skipped: &mut Vec<Probe>) -> Option<(Vec<Network>, Probe)> {
        with_networks(|known| {
            let mut found = None;
            for (networks, probes) in &mut self.0 {
                match known.admit(networks, now) {
                    Admission::Ask => {
                        found = probes.pop_front().map(|probe| (networks.clone(), probe));
                        break;
                    }
                    Admission::Wait => {}
                    Admission::Silent => skipped.extend(probes.drain(..)),
                }
            }
            self.0.retain(|(_, probes)| !probes.is_empty());
            found
        })
    }
}

/// Check `probes` side by side and report each one as soon as it is known, so
/// silent hosts do not hold up the others. A single host is always asked; of
/// more, those in networks that do not answer are only reported as such.
async fn probe_batch<F>(
    probes: Vec<Probe>,
    slots: &'static Semaphore,
    check: impl Fn(String, u16) -> F,
    mut stop: watch::Receiver<u64>,
    mut on_status: impl FnMut(HostStatus),
) where
    F: Future<Output = Reach> + Send + 'static,
{
    // A clicked host does not wait behind a long batch.
    if let [probe] = probes.as_slice() {
        let networks = networks_of(&probe.host);
        with_networks(|known| known.asked(&networks));
        let reach = check(probe.host.clone(), probe.port).await;
        with_networks(|known| known.ended(&networks, answered(reach), Instant::now()));
        on_status(status_of(&probe.node_id, reach));
        return;
    }
    let at_once = if probes.len() > LONG_BATCH {
        LONG_BATCH_AT_ONCE
    } else {
        usize::MAX
    };
    let mut queue = Queue::new(probes);
    let mut running = tokio::task::JoinSet::new();
    let mut asking: HashMap<String, Vec<Network>> = HashMap::new();
    let mut without_reply: Vec<(Vec<Network>, String)> = Vec::new();
    loop {
        let mut skipped = Vec::new();
        while running.len() < at_once {
            let Some((networks, probe)) = queue.next(Instant::now(), &mut skipped) else {
                break;
            };
            asking.insert(probe.node_id.clone(), networks);
            let answer = check(probe.host, probe.port);
            running.spawn(async move {
                let _slot = slots.acquire().await.ok();
                (probe.node_id, answer.await)
            });
        }
        for probe in skipped {
            on_status(network_silent(probe.node_id));
        }
        let done = tokio::select! {
            done = running.join_next() => done,
            _ = stop.changed() => break,
        };
        let Some(done) = done else {
            if queue.0.is_empty() {
                break;
            }
            // Another batch asks the first hosts of the networks that are left.
            tokio::time::sleep(Duration::from_millis(200)).await;
            continue;
        };
        let Ok((node_id, reach)) = done else { continue };
        let Some(networks) = asking.remove(&node_id) else {
            continue;
        };
        let silent = with_networks(|known| known.ended(&networks, answered(reach), Instant::now()));
        on_status(status_of(&node_id, reach));
        if reach == Reach::NoReply {
            without_reply.push((networks.clone(), node_id));
        }
        if silent {
            // The first hosts of the network shared its fate, they are not broken.
            without_reply.retain(|(of, node_id)| {
                let same = networks.iter().any(|network| {
                    of.contains(network) && with_networks(|known| known.is_silent(network))
                });
                if same {
                    on_status(network_silent(node_id.clone()));
                }
                !same
            });
        }
    }
    for networks in asking.into_values() {
        with_networks(|known| known.stopped(&networks));
    }
}

/// Whether the host or something in front of it said anything at all.
fn answered(reach: Reach) -> bool {
    !matches!(reach, Reach::NoReply | Reach::NameNotFound)
}

fn status_of(node_id: &str, reach: Reach) -> HostStatus {
    let (state, latency_ms) = reach_state(reach);
    HostStatus {
        node_id: node_id.to_owned(),
        state,
        latency_ms,
    }
}

fn network_silent(node_id: String) -> HostStatus {
    HostStatus {
        node_id,
        state: ReachState::NetworkSilent,
        latency_ms: None,
    }
}

/// End all running batches: the vault was locked or the user stopped a check.
#[tauri::command]
pub fn probe_stop() {
    STOPS.send_modify(|count| *count += 1);
}

/// Check many connections at once; every result goes to `on_status` when it
/// is known, and the call returns after the last one. `fresh`: also ask in
/// networks that did not answer lately. Folders and unknown ids are skipped.
/// Refused while the vault is locked.
#[tauri::command]
pub async fn probe_nodes_batch(
    ids: Vec<String>,
    fresh: bool,
    on_status: Channel<HostStatus>,
    state: State<'_, AppState>,
) -> AppResult<()> {
    let stop = STOPS.subscribe();
    let probes = with_vault(state.vault_slot(), move |vault| {
        if !vault.is_unlocked() {
            return Err(AppError::Invalid("vault is locked".into()));
        }
        let tree = full_tree(vault)?;
        let mut probes = Vec::new();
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
                probes.push(Probe {
                    node_id: raw.clone(),
                    host,
                    port,
                });
            }
        }
        Ok(probes)
    })
    .await?;
    if fresh {
        with_networks(Networks::forget_silence);
    }
    let check = |host: String, port| async move { check_host(&host, port).await };
    probe_batch(probes, &CHECK_SLOTS, check, stop, |status| {
        // The window may be gone by now.
        let _ = on_status.send(status);
    })
    .await;
    Ok(())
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
    let (state, latency_ms) = reach_state(check_host(&host, port).await);
    Ok(EndpointStatus {
        online: state == ReachState::Online,
        latency_ms,
    })
}

/// Result of [`network_way`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NetworkWay {
    /// A network card with a cable.
    Wired(AdapterInfo),
    /// Wi-Fi.
    Wifi(AdapterInfo),
    /// Mobile data.
    Mobile(AdapterInfo),
    /// The adapter of a VPN program.
    Vpn(AdapterInfo),
    /// A virtual or unknown adapter.
    Other(AdapterInfo),
    /// The host is this computer.
    ThisComputer,
    /// No adapter leads there.
    NoRoute,
    /// The host name has no address.
    NameNotFound,
}

/// An adapter of this computer.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AdapterInfo {
    /// Name in the settings of the system.
    pub name: String,
    /// The device behind it; may be empty.
    pub description: String,
    /// Address of this computer in that network.
    pub address: String,
}

impl From<Way> for NetworkWay {
    fn from(way: Way) -> Self {
        let Adapter {
            kind,
            name,
            description,
            address,
        } = match way {
            Way::Adapter(adapter) => adapter,
            Way::ThisComputer => return Self::ThisComputer,
            Way::NoRoute => return Self::NoRoute,
            Way::NameNotFound => return Self::NameNotFound,
        };
        let info = AdapterInfo {
            name,
            description,
            address: address.to_string(),
        };
        match kind {
            AdapterKind::Wired => Self::Wired(info),
            AdapterKind::Wifi => Self::Wifi(info),
            AdapterKind::Mobile => Self::Mobile(info),
            AdapterKind::Vpn => Self::Vpn(info),
            AdapterKind::Other => Self::Other(info),
        }
    }
}

/// Which network adapter leads to a host. Sends nothing to it.
#[tauri::command]
pub async fn network_way(protocol: Protocol, host: String) -> AppResult<NetworkWay> {
    let (host, _) = probe_address(protocol, host.trim(), protocol.default_port())?;
    Ok(way_to(crate::jump::bare(&host)).await.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustremote_core::{Connection, ConnectionTree, Settings};
    use rustremote_crypto::SecretString;

    #[test]
    fn an_rdp_mode_is_set_on_one_host_only() {
        let mut vault = Vault::open_in_memory().unwrap();
        vault.initialize(&SecretString::new("master")).unwrap();
        let mut tree = ConnectionTree::new();
        let folder = tree.add_folder(None, "Old").unwrap();
        let mut host = |name: &str| {
            let conn = Connection {
                host: name.into(),
                ..Connection::default()
            };
            tree.add_connection(Some(folder), name, conn).unwrap()
        };
        let (a, b) = (host("a"), host("b"));
        vault.save_tree(&tree).unwrap();

        let native = RdpMode::EmbeddedNative;
        assert!(set_rdp_mode(&mut vault, a, native).unwrap().is_some());
        let tree = vault.load_tree().unwrap();
        let mode = |id| tree.resolve_settings(id).unwrap().rdp_mode;
        assert_eq!((mode(a), mode(b)), (native, RdpMode::default()));
        assert_eq!(
            tree.get(folder).unwrap().settings().rdp_mode,
            Inheritable::Inherit
        );

        // Already so, also when it comes from the folder: nothing to save or announce.
        assert!(set_rdp_mode(&mut vault, a, native).unwrap().is_none());
        let mut tree = vault.load_tree().unwrap();
        tree.get_mut(folder).unwrap().settings_mut().rdp_mode = Inheritable::Value(native);
        vault.save_tree(&tree).unwrap();
        assert!(set_rdp_mode(&mut vault, b, native).unwrap().is_none());
    }

    #[test]
    fn nla_is_turned_off_for_one_host_only() {
        let mut vault = Vault::open_in_memory().unwrap();
        vault.initialize(&SecretString::new("master")).unwrap();
        let mut tree = ConnectionTree::new();
        let folder = tree.add_folder(None, "Old").unwrap();
        let mut host = |name: &str| {
            let conn = Connection {
                host: name.into(),
                ..Connection::default()
            };
            tree.add_connection(Some(folder), name, conn).unwrap()
        };
        let (a, b) = (host("a"), host("b"));
        vault.save_tree(&tree).unwrap();

        assert!(set_without_nla(&mut vault, a).unwrap().is_some());
        assert!(set_without_nla(&mut vault, a).unwrap().is_none());
        let tree = vault.load_tree().unwrap();
        let off = |id| tree.resolve_settings(id).unwrap().rdp_no_nla;
        assert_eq!((off(a), off(b)), (true, false));
        assert!(tree.get(folder).unwrap().settings().rdp_no_nla.is_inherit());
    }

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

    fn probe(node_id: String, host: impl Into<String>, port: u16) -> Probe {
        Probe {
            node_id,
            host: host.into(),
            port,
        }
    }

    async fn real_check(host: String, port: u16) -> Reach {
        check_host(&host, port).await
    }

    #[tokio::test]
    async fn batch_probe_reports_every_host_with_its_state() {
        static SLOTS: Semaphore = Semaphore::const_new(3);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let open = listener.local_addr().unwrap().port();
        let closed = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let probes = (0..20)
            .map(|i| {
                let port = if i % 2 == 0 { open } else { closed };
                probe(format!("n{i}"), "127.0.0.1", port)
            })
            .collect();
        let mut results = HashMap::new();
        probe_batch(probes, &SLOTS, real_check, STOPS.subscribe(), |status| {
            results.insert(status.node_id.clone(), status);
        })
        .await;
        assert_eq!(results.len(), 20);
        for i in 0..20 {
            let status = &results[&format!("n{i}")];
            let expected = if i % 2 == 0 {
                ReachState::Online
            } else {
                ReachState::PortClosed
            };
            assert_eq!(status.state, expected, "{status:?}");
            assert_eq!(status.latency_ms.is_some(), i % 2 == 0);
        }
    }

    #[tokio::test]
    async fn a_single_host_does_not_wait_for_a_free_slot() {
        static NONE_FREE: Semaphore = Semaphore::const_new(0);
        let mut results = Vec::new();
        let one = vec![probe("n".to_owned(), "", 22)];
        probe_batch(one, &NONE_FREE, real_check, STOPS.subscribe(), |status| {
            results.push(status)
        })
        .await;
        assert_eq!(results[0].state, ReachState::NameNotFound);
    }

    /// Check `probes` against pretended hosts: the ones `answers` picks answer
    /// after 20 ms, all others keep silent for the 4 seconds of a real check.
    /// Returns the last state of every host, the number of hosts asked and the
    /// time it took.
    async fn pretend(
        probes: Vec<Probe>,
        answers: fn(&str) -> bool,
    ) -> (HashMap<String, ReachState>, usize, Duration) {
        static SLOTS: Semaphore = Semaphore::const_new(64);
        let asked = std::sync::atomic::AtomicUsize::new(0);
        let start = Instant::now();
        let check = |host: String, _| {
            asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            async move {
                if answers(&host) {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                    Reach::Online { latency_ms: 20 }
                } else {
                    tokio::time::sleep(Duration::from_secs(4)).await;
                    Reach::NoReply
                }
            }
        };
        let mut states = HashMap::new();
        let (_running, stop) = watch::channel(0);
        probe_batch(probes, &SLOTS, check, stop, |status| {
            states.insert(status.node_id, status.state);
        })
        .await;
        (states, asked.into_inner(), start.elapsed())
    }

    fn count(states: &HashMap<String, ReachState>, state: ReachState) -> usize {
        states.values().filter(|s| **s == state).count()
    }

    #[tokio::test(start_paused = true)]
    async fn hosts_behind_a_closed_vpn_are_not_asked_one_by_one() {
        // 5000 hosts, 25 in each of 200 networks; only 10.100.0.* to 10.100.19.* answer.
        let probes = (0..5000)
            .map(|i| {
                let net = i / 25;
                let host = if net < 20 {
                    format!("10.100.{net}.{}", i % 25 + 1)
                } else {
                    format!("10.{}.{}.{}", 101 + net % 9, net, i % 25 + 1)
                };
                probe(format!("n{i}"), host, 22)
            })
            .collect();
        let (states, asked, took) = pretend(probes, |host| host.starts_with("10.100.")).await;
        assert_eq!(states.len(), 5000);
        assert_eq!(count(&states, ReachState::Online), 500);
        assert_eq!(count(&states, ReachState::NetworkSilent), 4500);
        // Twelve for each of the nine large networks.
        assert_eq!(asked, 500 + 9 * 12);
        assert!(took < Duration::from_secs(15), "{took:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn dead_hosts_of_a_network_that_answers_are_all_asked() {
        let probes = (1..=100)
            .map(|i| probe(format!("n{i}"), format!("10.90.1.{i}"), 22))
            .collect();
        let (states, asked, _) = pretend(probes, |host| host.ends_with('1')).await;
        assert_eq!(asked, 100);
        assert_eq!(count(&states, ReachState::Online), 10);
        assert_eq!(count(&states, ReachState::NoReply), 90);
    }

    #[tokio::test(start_paused = true)]
    async fn a_stopped_batch_ends_at_once_and_frees_its_networks() {
        static SLOTS: Semaphore = Semaphore::const_new(64);
        let probes = |n: u8| {
            (1..=n)
                .map(|i| probe(format!("n{i}"), format!("10.91.1.{i}"), 22))
                .collect::<Vec<_>>()
        };
        let (stopper, stop) = watch::channel(0);
        let start = Instant::now();
        let never = |_, _| std::future::pending::<Reach>();
        let batch = probe_batch(probes(50), &SLOTS, never, stop, |_| {});
        let stopping = async {
            tokio::time::sleep(Duration::from_millis(500)).await;
            stopper.send_modify(|count| *count += 1);
        };
        tokio::join!(batch, stopping);
        assert_eq!(start.elapsed(), Duration::from_millis(500));
        let (states, asked, _) = pretend(probes(4), |_| true).await;
        assert_eq!((states.len(), asked), (4, 4));
    }

    #[test]
    fn states_reach_the_ui_in_snake_case() {
        let status = HostStatus {
            node_id: "n".into(),
            state: ReachState::NameNotFound,
            latency_ms: None,
        };
        assert_eq!(
            serde_json::to_value(status).unwrap(),
            serde_json::json!({"nodeId": "n", "state": "name_not_found", "latencyMs": null})
        );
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
