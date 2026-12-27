//! Import of servers, virtual machines and containers from Proxmox VE, Proxmox
//! Datacenter Manager, VMware vSphere and Nutanix.
//!
//! The inventory stays here between the comparison and the import, so the UI
//! only says which rows it wants.

use rustremote_core::device_passwords::{Address, LoginProtocol};
use rustremote_core::{DeviceLogin, NodeId, NodeKind, Protocol};
use rustremote_crypto::SecretString;
use rustremote_proto_ssh::ProtoSshError;
use rustremote_storage::Vault;
use rustremote_virtualization::{
    apply, apply_all, compare, compare_all, datacenter_id, read, split_address, suggested_folder,
    Cluster, Datacenter, Gone, Inventory, Links, Login, Problem, Row, Selection, Server, Source,
    VirtualError,
};
use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tauri::State;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::dto::TreeDto;
use crate::error::{AppError, AppResult};
use crate::login::{node_login, page_login};
use crate::state::{with_vault, AppState};

/// `app_kv` key of [`Links`], of all systems. The name is that of the first one.
const LINKS_KEY: &str = "proxmox_links";

fn load_links(vault: &Vault) -> AppResult<Links> {
    let text = vault.get_value(LINKS_KEY)?;
    // Unreadable: hosts are recognised by name and address again.
    Ok(text
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default())
}

/// Host part of the key under which the certificate of a server is pinned, apart
/// from its SSH key.
fn certificate_host(host: &str) -> String {
    format!("https://{host}")
}

/// Which stored login to use. Has no `Debug` on purpose.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum LoginChoice {
    /// Entry of the device password list.
    Device {
        /// Its id.
        id: Uuid,
    },
    /// Login of the SSH host with this address.
    Host,
    /// Typed by the user.
    Typed {
        /// API token id or user.
        username: String,
        /// Its secret or password.
        secret: String,
        /// Keep it in the device password list once it has worked.
        save: bool,
    },
}

/// A stored login offered for an address.
#[derive(Debug, Serialize)]
pub struct KnownLogin {
    /// Entry of the device list; `None` = login of the SSH host.
    id: Option<Uuid>,
    username: String,
    /// It is an API token.
    token: bool,
}

/// What is known about an address.
#[derive(Debug, Serialize)]
pub struct KnownLogins {
    logins: Vec<KnownLogin>,
    /// The vault has a master password; without one nothing can be saved.
    protected: bool,
}

/// Login of the first SSH host with the address `host`, unless the device list
/// has one for its page.
fn host_login(vault: &Vault, source: Source, host: &str) -> AppResult<Option<Login>> {
    // Prism has accounts of its own; elsewhere the page and SSH share them.
    if source == Source::Nutanix {
        return Ok(None);
    }
    let tree = vault.load_tree()?;
    let address = Address::parse(host);
    for node in tree.nodes() {
        let NodeKind::Connection(own) = &node.kind else {
            continue;
        };
        let protocol = tree.resolve_settings(node.id)?.protocol;
        if Address::parse(&own.host) != address
            || !matches!(protocol, Protocol::Ssh | Protocol::Sftp)
        {
            continue;
        }
        let found = page_login(
            vault,
            &tree,
            node.id,
            node_login(vault, &tree, node.id)?,
            host,
        )?;
        let username = found.resolved.username.filter(|name| !name.is_empty());
        if let (Some(username), Some(secret)) = (username, found.password) {
            return Ok(Some(Login { username, secret }));
        }
    }
    Ok(None)
}

fn known_logins(vault: &Vault, source: Source, host: &str) -> AppResult<Vec<KnownLogin>> {
    let address = Address::parse(host).ok_or(VirtualError::BadAddress)?;
    let mut logins: Vec<KnownLogin> = vault
        .device_logins()?
        .into_iter()
        .filter(|entry| entry.is_for(&address) && !entry.username.is_empty())
        .filter(|entry| matches!(entry.protocol, None | Some(LoginProtocol::Web)))
        // Only Proxmox knows these tokens.
        .filter(|entry| {
            matches!(source, Source::Proxmox | Source::ProxmoxDatacenter) || !entry.is_api_token()
        })
        .map(|entry| KnownLogin {
            id: Some(entry.id),
            token: entry.is_api_token(),
            username: entry.username,
        })
        .collect();
    logins.sort_by_key(|login| !login.token);
    if logins.iter().all(|login| login.token) {
        if let Some(login) = host_login(vault, source, host)? {
            logins.push(KnownLogin {
                id: None,
                username: login.username,
                token: false,
            });
        }
    }
    Ok(logins)
}

/// Stored logins for a typed address, API tokens first.
#[tauri::command]
pub async fn virtual_logins(
    source: Source,
    address: String,
    state: State<'_, AppState>,
) -> AppResult<KnownLogins> {
    let (host, _) = split_address(&address, source.default_port())?;
    with_vault(state.vault_slot(), move |vault| {
        Ok(KnownLogins {
            logins: known_logins(vault, source, &host)?,
            protected: !vault.is_passwordless()?,
        })
    })
    .await
}

/// What to read. Has no `Debug` on purpose.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchRequest {
    source: Source,
    address: String,
    login: LoginChoice,
    /// Fingerprint of a certificate the user has just accepted.
    trust: Option<String>,
}

/// Guests asked so far.
#[derive(Debug, Clone, Serialize)]
pub struct FetchProgress {
    done: usize,
    total: usize,
}

/// The inventory next to the tree.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Fetched {
    /// To be given to [`virtual_apply`].
    id: Uuid,
    /// Name of the cluster.
    name: String,
    rows: Vec<Row>,
    gone: Vec<Gone>,
    templates: usize,
    /// Folder of the last import from this cluster.
    folder: Option<NodeId>,
    /// The clusters of a Datacenter Manager.
    clusters: Vec<ClusterDto>,
}

/// A cluster of a Datacenter Manager.
#[derive(Debug, Serialize)]
pub struct ClusterDto {
    name: String,
    /// Why it was not read itself.
    problem: Option<Problem>,
    /// Running guests whose address only the cluster itself can tell.
    unknown: usize,
    /// Address to start with for a login.
    address: String,
}

impl From<&Cluster> for ClusterDto {
    fn from(cluster: &Cluster) -> Self {
        let first = cluster.endpoints.first();
        Self {
            name: cluster.name.clone(),
            problem: cluster.problem,
            unknown: cluster.unknown(),
            address: first.map_or_else(String::new, |at| match at.port {
                8006 => at.host.clone(),
                port if at.host.contains(':') => format!("[{}]:{port}", at.host),
                port => format!("{}:{port}", at.host),
            }),
        }
    }
}

/// Keep a typed login that has worked. One with the same user is replaced.
fn save_login(vault: &mut Vault, host: &str, username: &str, secret: &str) -> AppResult<()> {
    let web = Some(LoginProtocol::Web);
    let mut entry = DeviceLogin::checked(Uuid::new_v4(), host, "", web, username)?;
    let known = vault.device_logins()?;
    if let Some(same) = known.iter().find(|known| known.key() == entry.key()) {
        entry.id = same.id;
    }
    Ok(vault.update_device_logins(&[(entry, Some(SecretString::new(secret)))], &[])?)
}

fn take_login(vault: &Vault, source: Source, host: &str, choice: LoginChoice) -> AppResult<Login> {
    match choice {
        LoginChoice::Typed {
            username, secret, ..
        } => {
            let secret = Zeroizing::new(secret);
            match username.trim().is_empty() || secret.is_empty() {
                true => Err(AppError::LoginRequired),
                false => Ok(Login { username, secret }),
            }
        }
        LoginChoice::Host => host_login(vault, source, host)?.ok_or(AppError::LoginRequired),
        LoginChoice::Device { id } => {
            let address = Address::parse(host).ok_or(VirtualError::BadAddress)?;
            // Never sent to another address than the one it is stored for.
            let entry = vault
                .device_logins()?
                .into_iter()
                .find(|entry| entry.id == id && entry.is_for(&address))
                .ok_or(AppError::LoginRequired)?;
            let secret = vault.device_password(id)?.ok_or(AppError::LoginRequired)?;
            Ok(Login {
                username: entry.username,
                secret: Zeroizing::new(secret.expose().to_owned()),
            })
        }
    }
}

/// What was read, kept between the comparison and the import.
#[derive(Clone)]
pub enum Kept {
    /// One system.
    One(Inventory),
    /// The clusters of a Datacenter Manager.
    All {
        /// Id of the Datacenter Manager in [`Links`].
        datacenter: String,
        /// Its address.
        name: String,
        /// Its clusters.
        clusters: Vec<Cluster>,
    },
}

/// `kept` next to the tree.
fn compared(vault: &Vault, id: Uuid, kept: &Kept) -> AppResult<Fetched> {
    let (tree, links) = (vault.load_tree()?, load_links(vault)?);
    Ok(match kept {
        Kept::One(inventory) => {
            let plan = compare(&tree, &links, inventory);
            Fetched {
                id,
                folder: suggested_folder(&tree, &links, &inventory.cluster_id),
                name: inventory.name.clone(),
                rows: plan.rows,
                gone: plan.gone,
                templates: inventory.templates,
                clusters: Vec::new(),
            }
        }
        Kept::All {
            datacenter,
            name,
            clusters,
        } => {
            let plan = compare_all(&tree, &links, clusters);
            Fetched {
                id,
                folder: suggested_folder(&tree, &links, datacenter),
                name: name.clone(),
                rows: plan.rows,
                gone: plan.gone,
                templates: clusters.iter().map(|c| c.inventory.templates).sum(),
                clusters: clusters.iter().map(ClusterDto::from).collect(),
            }
        }
    })
}

/// The server of a request, with the certificate it is expected to have.
struct Reached {
    server: Server,
    login: Login,
    /// The certificate was accepted before.
    pinned: bool,
}

impl Reached {
    async fn new(state: &AppState, request: &mut FetchRequest) -> AppResult<Self> {
        let source = request.source;
        let (host, port) = split_address(&request.address, source.default_port())?;
        let choice = std::mem::replace(&mut request.login, LoginChoice::Host);
        let trust = request.trust.clone();
        with_vault(state.vault_slot(), move |vault| {
            let known = vault.known_host(&certificate_host(&host), port)?;
            Ok(Self {
                login: take_login(vault, source, &host, choice)?,
                pinned: known.is_some(),
                server: Server {
                    host,
                    port,
                    trusted: trust.or(known),
                },
            })
        })
        .await
    }

    /// An unknown certificate becomes a question to the user.
    fn error(&self, err: VirtualError) -> AppError {
        let VirtualError::UntrustedCertificate { fingerprint } = err else {
            return err.into();
        };
        let (host, port) = (self.server.host.clone(), self.server.port);
        match self.pinned {
            false => AppError::CertificateUnknown {
                host,
                port,
                fingerprint,
            },
            true => AppError::CertificateChanged {
                host,
                port,
                fingerprint,
            },
        }
    }

    /// Keep what the user has accepted or typed, now that it has worked.
    fn remember(&self, vault: &mut Vault, trust: Option<&str>, save: bool) -> AppResult<()> {
        let host = &self.server.host;
        if let Some(fingerprint) = trust {
            vault.trust_host(&certificate_host(host), self.server.port, fingerprint)?;
        }
        if save {
            save_login(vault, host, &self.login.username, &self.login.secret)?;
        }
        Ok(())
    }
}

/// Stored ways into a cluster of a Datacenter Manager: for each address the
/// login that would be offered first. The login of the Datacenter Manager itself,
/// at `own`, is never used for a cluster. Neither is the fingerprint it lists:
/// it names the addresses too, so it could lead a login to a server of its own.
/// A certificate Windows does not trust has to be accepted here once.
fn ways(vault: &Vault, own: &str, cluster: &Cluster) -> AppResult<Vec<(Server, Login)>> {
    let mut ways = Vec::new();
    for at in &cluster.endpoints {
        if Address::parse(&at.host) == Address::parse(own) {
            continue;
        }
        let known = known_logins(vault, Source::Proxmox, &at.host)?;
        let Some(first) = known.into_iter().next() else {
            continue;
        };
        let choice = first
            .id
            .map_or(LoginChoice::Host, |id| LoginChoice::Device { id });
        // An entry without a password is no way in.
        let Ok(login) = take_login(vault, Source::Proxmox, &at.host, choice) else {
            continue;
        };
        let pinned = vault.known_host(&certificate_host(&at.host), at.port)?;
        let server = Server {
            host: at.host.clone(),
            port: at.port,
            trusted: pinned,
        };
        ways.push((server, login));
    }
    // An unknown certificate ends the attempt: the accepted ones go first.
    ways.sort_by_key(|(server, _)| server.trusted.is_none());
    Ok(ways)
}

async fn read_all(
    state: &AppState,
    reached: &Reached,
    progress: &mut (dyn FnMut(usize, usize) + Send),
) -> AppResult<Kept> {
    let server = &reached.server;
    let datacenter = Datacenter::open(server, &reached.login)
        .await
        .map_err(|err| reached.error(err))?;
    let (clusters, own) = (datacenter.clusters.clone(), server.host.clone());
    let ways = with_vault(state.vault_slot(), move |vault| {
        clusters
            .iter()
            .map(|cluster| ways(vault, &own, cluster))
            .collect()
    })
    .await?;
    Ok(Kept::All {
        datacenter: datacenter_id(&server.host, server.port),
        name: server.host.clone(),
        clusters: datacenter.read(ways, progress).await?,
    })
}

/// Read the inventory of a cluster, or of all clusters of a Datacenter Manager,
/// and compare it with the tree.
#[tauri::command]
pub async fn virtual_fetch(
    mut request: FetchRequest,
    transfer_id: String,
    on_progress: Channel<FetchProgress>,
    state: State<'_, AppState>,
) -> AppResult<Fetched> {
    let running = state.start_transfer(transfer_id);
    let save = matches!(request.login, LoginChoice::Typed { save: true, .. });
    let reached = Reached::new(&state, &mut request).await?;
    let mut progress = |done, total| {
        // The window may be gone; the caller finds out by itself.
        let _ = on_progress.send(FetchProgress { done, total });
    };
    let work = async {
        match request.source {
            Source::ProxmoxDatacenter => read_all(&state, &reached, &mut progress).await,
            source => read(source, &reached.server, &reached.login, &mut progress)
                .await
                .map(Kept::One)
                .map_err(|err| reached.error(err)),
        }
    };
    let kept = tokio::select! {
        biased;
        () = running.cancel.cancelled() => return Err(ProtoSshError::Cancelled.into()),
        done = work => done?,
    };
    let id = Uuid::new_v4();
    let shown = kept.clone();
    let fetched = with_vault(state.vault_slot(), move |vault| {
        reached.remember(vault, request.trust.as_deref(), save)?;
        compared(vault, id, &shown)
    })
    .await?;
    state.set_inventory(Some((id, kept)));
    Ok(fetched)
}

/// Read the cluster `name` of the Datacenter Manager inventory `id` itself, with
/// a login of its own, and compare everything again.
#[tauri::command]
pub async fn virtual_cluster(
    id: Uuid,
    name: String,
    mut request: FetchRequest,
    transfer_id: String,
    on_progress: Channel<FetchProgress>,
    state: State<'_, AppState>,
) -> AppResult<Fetched> {
    let missing = || AppError::Invalid("the inventory is no longer there".into());
    let Some(Kept::All {
        datacenter,
        name: address,
        mut clusters,
    }) = state.inventory(id)
    else {
        return Err(missing());
    };
    let cluster = clusters
        .iter_mut()
        .find(|cluster| cluster.name == name)
        .ok_or_else(missing)?;
    request.source = Source::Proxmox;
    let running = state.start_transfer(transfer_id);
    let save = matches!(request.login, LoginChoice::Typed { save: true, .. });
    let reached = Reached::new(&state, &mut request).await?;
    let mut progress = |done, total| {
        let _ = on_progress.send(FetchProgress { done, total });
    };
    let way = [(reached.server.clone(), reached.login.clone())];
    let done = tokio::select! {
        biased;
        () = running.cancel.cancelled() => return Err(ProtoSshError::Cancelled.into()),
        done = cluster.read(&way, &mut progress) => done,
    };
    done.map_err(|err| reached.error(err))?;
    let kept = Kept::All {
        datacenter,
        name: address,
        clusters,
    };
    let shown = kept.clone();
    let fetched = with_vault(state.vault_slot(), move |vault| {
        reached.remember(vault, request.trust.as_deref(), save)?;
        compared(vault, id, &shown)
    })
    .await?;
    state.set_inventory(Some((id, kept)));
    Ok(fetched)
}

/// Result of [`virtual_apply`].
#[derive(Debug, Serialize)]
pub struct Imported {
    tree: TreeDto,
    added: usize,
    updated: usize,
}

/// Take the picked rows of the inventory `id` over into the tree.
#[tauri::command]
pub async fn virtual_apply(
    id: Uuid,
    selection: Selection,
    state: State<'_, AppState>,
) -> AppResult<Imported> {
    let kept = state
        .inventory(id)
        .ok_or_else(|| AppError::Invalid("the inventory is no longer there".into()))?;
    with_vault(state.vault_slot(), move |vault| {
        let (mut tree, mut links) = (vault.load_tree()?, load_links(vault)?);
        let done = match &kept {
            Kept::One(inventory) => apply(&mut tree, &mut links, inventory, &selection)?,
            Kept::All {
                datacenter,
                clusters,
                ..
            } => apply_all(&mut tree, &mut links, datacenter, clusters, &selection)?,
        };
        let text = serde_json::to_string(&links).map_err(|_| AppError::Join)?;
        vault.save_tree(&tree)?;
        vault.set_value(LINKS_KEY, &text)?;
        Ok(Imported {
            tree: TreeDto::from_tree(&tree),
            added: done.added,
            updated: done.updated,
        })
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustremote_core::{Connection, Inheritable, Settings};
    use rustremote_crypto::KdfParams;

    const HOST: &str = "10.0.0.1";

    fn vault() -> Vault {
        let mut vault = Vault::open_in_memory().unwrap();
        vault
            .initialize_with_params(
                &SecretString::new("master-1"),
                KdfParams::with_costs(1024, 1, 1, [7; 16]),
            )
            .unwrap();
        vault
    }

    fn names(vault: &Vault) -> Vec<(String, bool)> {
        let known = known_logins(vault, Source::Proxmox, HOST).unwrap();
        known.into_iter().map(|l| (l.username, l.token)).collect()
    }

    #[test]
    fn a_typed_token_is_saved_once_and_offered_first() {
        let mut vault = vault();
        save_login(&mut vault, HOST, "root@pam", "pw").unwrap();
        save_login(&mut vault, HOST, "monitor@pve!rr", "old").unwrap();
        save_login(&mut vault, HOST, "monitor@pve!rr", "new").unwrap();
        assert_eq!(
            names(&vault),
            [("monitor@pve!rr".into(), true), ("root@pam".into(), false)]
        );
        assert!(known_logins(&vault, Source::Vmware, HOST)
            .unwrap()
            .iter()
            .all(|l| !l.token));
        let id = known_logins(&vault, Source::Proxmox, HOST).unwrap()[0]
            .id
            .unwrap();
        let login = take_login(&vault, Source::Proxmox, HOST, LoginChoice::Device { id }).unwrap();
        assert_eq!(login.secret.as_str(), "new");
        // Not for another server.
        assert!(take_login(
            &vault,
            Source::Proxmox,
            "10.0.0.2",
            LoginChoice::Device { id }
        )
        .is_err());
    }

    #[test]
    fn the_ssh_login_of_the_host_is_offered() {
        let mut vault = vault();
        assert!(names(&vault).is_empty());
        let cref = rustremote_core::settings::CredentialRef("c".into());
        vault
            .put_credential(&cref, &SecretString::new("pw"))
            .unwrap();
        let mut tree = vault.load_tree().unwrap();
        let settings = Settings {
            username: Inheritable::Value(Some("root".into())),
            credential: Inheritable::Value(Some(cref)),
            ..Settings::default()
        };
        let host = Connection {
            host: HOST.into(),
            settings,
            ..Connection::default()
        };
        tree.add_connection(None, "pve1", host).unwrap();
        vault.save_tree(&tree).unwrap();
        assert_eq!(names(&vault), [("root".into(), false)]);
        let login = take_login(&vault, Source::Proxmox, HOST, LoginChoice::Host).unwrap();
        assert_eq!(
            (login.username.as_str(), login.secret.as_str()),
            ("root", "pw")
        );
        assert!(take_login(&vault, Source::Proxmox, "10.0.0.2", LoginChoice::Host).is_err());
        assert!(take_login(&vault, Source::Vmware, HOST, LoginChoice::Host).is_ok());
        assert!(take_login(&vault, Source::Nutanix, HOST, LoginChoice::Host).is_err());
    }

    #[test]
    fn a_cluster_is_read_with_its_own_logins_only() {
        let mut vault = vault();
        // Of the Datacenter Manager.
        save_login(&mut vault, "10.0.0.250", "monitor@pdm!rr", "pdm").unwrap();
        save_login(&mut vault, "10.0.0.2", "root@pam", "pw").unwrap();
        save_login(&mut vault, "10.0.0.2", "monitor@pve!rr", "token").unwrap();
        vault
            .trust_host(&certificate_host("10.0.0.2"), 8006, "PINNED")
            .unwrap();
        let at = |host: &str| rustremote_virtualization::Endpoint {
            host: host.into(),
            port: 8006,
        };
        let mut cluster = Cluster {
            name: "a".into(),
            listed_id: "pdm:10.0.0.250:8443/a".into(),
            inventory: Inventory {
                cluster_id: "pdm:10.0.0.250:8443/a".into(),
                name: "a".into(),
                items: Vec::new(),
                templates: 0,
            },
            endpoints: vec![at(HOST), at("10.0.0.2")],
            problem: Some(Problem::NoLogin),
        };
        let found = ways(&vault, "10.0.0.250", &cluster).unwrap();
        assert_eq!(found.len(), 1);
        let (server, login) = &found[0];
        assert_eq!(
            (server.host.as_str(), server.trusted.as_deref()),
            ("10.0.0.2", Some("PINNED"))
        );
        assert_eq!(
            (login.username.as_str(), login.secret.as_str()),
            ("monitor@pve!rr", "token")
        );
        cluster.endpoints.truncate(1);
        assert!(ways(&vault, "10.0.0.250", &cluster).unwrap().is_empty());
        save_login(&mut vault, HOST, "root@pam", "pw").unwrap();
        let found = ways(&vault, "10.0.0.250", &cluster).unwrap();
        assert_eq!(found[0].0.trusted, None);
        // The node with an accepted certificate is asked first.
        cluster.endpoints.push(at("10.0.0.2"));
        let found = ways(&vault, "10.0.0.250", &cluster).unwrap();
        let hosts: Vec<_> = found.iter().map(|(at, _)| at.host.as_str()).collect();
        assert_eq!(hosts, ["10.0.0.2", HOST]);
        cluster.endpoints.pop();
        // It runs on the node itself: whose login is whose cannot be told.
        assert!(ways(&vault, HOST, &cluster).unwrap().is_empty());
    }
}
