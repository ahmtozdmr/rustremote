//! Team lists in the vault, and team hosts beside the personal ones.
//!
//! The personal tree never contains a node of a team: every command that changes
//! the tree works on the personal one, so a team host cannot be changed by
//! accident, and the personal backup and export stay free of team data.
//! Commands that only read or connect use [`full_tree`].

pub mod script;
pub mod store;
pub mod usage;

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Deref;

use rustremote_core::colors::normalize_color;
use rustremote_core::protocol::SshAuthMethod;
use rustremote_core::settings::CredentialRef;
use rustremote_core::{ConnectionTree, Inheritable, Node, NodeId, NodeKind, Protocol};
use rustremote_crypto::SecretString;
use rustremote_storage::vault::TEAM_IDENTITY;
use rustremote_storage::Vault;
use rustremote_team::{Keys, PublicKey, SealSeed, SigningSeed, TeamError, TeamList, TeamLogin};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::error::{AppError, AppResult};
use crate::login::{node_login, own_device_login, Login, PasswordSource, Secrecy};
use crate::target::TypedLogin;
use crate::team::store::SftpLogin;

const LIST_PREFIX: &str = "team-list:";
/// `app_kv` key of what a person sets for team hosts themselves. Node ids and
/// colours only.
const PREFS_KV: &str = "team_prefs";
const MAX_RECENT: usize = 10;

fn list_ref(id: Uuid) -> CredentialRef {
    CredentialRef(format!("{LIST_PREFIX}{id}"))
}

fn sftp_ref(list: Uuid) -> CredentialRef {
    CredentialRef(format!("team-sftp:{list}"))
}

/// Addresses this person's domain password was sent to, by host.
fn seen_ref(list: Uuid) -> CredentialRef {
    CredentialRef(format!("team-seen:{list}"))
}

fn own_ref(node: NodeId) -> CredentialRef {
    CredentialRef(format!("team-login:{node}"))
}

fn read<T: DeserializeOwned>(vault: &Vault, cref: &CredentialRef) -> AppResult<Option<T>> {
    let Some(secret) = vault.get_credential(cref)? else {
        return Ok(None);
    };
    serde_json::from_str(secret.expose())
        .map(Some)
        .map_err(|_| AppError::Invalid(format!("stored entry {}", cref.0)))
}

fn write<T: Serialize>(vault: &Vault, cref: &CredentialRef, value: &T) -> AppResult<()> {
    let json = serde_json::to_string(value).map_err(|_| AppError::Invalid("team data".into()))?;
    Ok(vault.put_credential(cref, &SecretString::new(json))?)
}

/// Who this person is in their teams. The keys never leave the vault.
#[derive(Clone)]
pub struct Identity {
    /// Name others see.
    pub name: String,
    /// The keys.
    pub keys: Keys,
}

/// [`Identity`] as it is stored.
#[derive(Serialize, Deserialize)]
struct StoredIdentity {
    name: String,
    sign: SigningSeed,
    /// Missing in vaults from before there were shared passwords.
    #[serde(default)]
    seal: Option<SealSeed>,
}

impl Identity {
    /// Who others know this person by.
    pub fn public(&self) -> PublicKey {
        self.keys.public()
    }

    fn save(&self, vault: &Vault) -> AppResult<()> {
        let stored = StoredIdentity {
            name: self.name.clone(),
            sign: self.keys.sign.clone(),
            seal: Some(self.keys.seal.clone()),
        };
        write(vault, &CredentialRef(TEAM_IDENTITY.into()), &stored)
    }
}

/// The identity, if there is one.
pub fn identity(vault: &Vault) -> AppResult<Option<Identity>> {
    if !vault.is_unlocked() {
        return Ok(None);
    }
    let stored: Option<StoredIdentity> = read(vault, &CredentialRef(TEAM_IDENTITY.into()))?;
    let Some(StoredIdentity { name, sign, seal }) = stored else {
        return Ok(None);
    };
    let known = seal.is_some();
    let seal = seal.unwrap_or_else(SealSeed::generate);
    let me = Identity {
        name,
        keys: Keys { sign, seal },
    };
    if !known {
        me.save(vault)?;
    }
    Ok(Some(me))
}

/// The identity, made on first use. A key is not kept in a vault that opens
/// without a master password.
pub fn need_identity(vault: &Vault, name: &str) -> AppResult<Identity> {
    if let Some(known) = identity(vault)? {
        return Ok(known);
    }
    if vault.is_passwordless()? {
        return Err(AppError::TeamMasterPassword);
    }
    let name = name.trim();
    if name.is_empty() {
        return Err(AppError::Invalid("name is empty".into()));
    }
    let made = Identity {
        name: name.to_owned(),
        keys: Keys::generate(),
    };
    made.save(vault)?;
    Ok(made)
}

/// Ids of the lists in this vault.
pub fn list_ids(vault: &Vault) -> AppResult<Vec<Uuid>> {
    let refs = vault.list_credential_refs()?;
    Ok(refs
        .iter()
        .filter_map(|cref| cref.0.strip_prefix(LIST_PREFIX))
        .filter_map(|id| Uuid::parse_str(id).ok())
        .collect())
}

/// One list.
pub fn load_list(vault: &Vault, id: Uuid) -> AppResult<TeamList> {
    read(vault, &list_ref(id))?.ok_or_else(|| AppError::Invalid("unknown team list".into()))
}

/// All lists; none while the vault is locked. One that cannot be read is left
/// out, the others and the personal tree stay usable.
pub fn load_lists(vault: &Vault) -> AppResult<Vec<TeamList>> {
    if !vault.is_unlocked() {
        return Ok(Vec::new());
    }
    let mut lists = Vec::new();
    for id in list_ids(vault)? {
        match load_list(vault, id) {
            Ok(list) => lists.push(list),
            Err(err) => tracing::warn!("team list {id} could not be read: {err}"),
        }
    }
    lists.sort_by_key(|list| list.name().to_lowercase());
    Ok(lists)
}

/// Store a list.
pub fn save_list(vault: &Vault, list: &TeamList) -> AppResult<()> {
    write(vault, &list_ref(list.id), list)
}

/// Login at the SFTP server of a list.
pub fn sftp_login(vault: &Vault, list: Uuid) -> AppResult<Option<SftpLogin>> {
    let mut login: Option<SftpLogin> = read(vault, &sftp_ref(list))?;
    if let Some(login) = &mut login {
        login.modern_only = crate::target::modern_ssh_only(vault)?;
    }
    Ok(login)
}

/// Store the login at the SFTP server of a list.
pub fn save_sftp_login(vault: &Vault, list: Uuid, login: &SftpLogin) -> AppResult<()> {
    write(vault, &sftp_ref(list), login)
}

/// Remove a list with everything this person stored for its hosts.
pub fn forget_list(vault: &Vault, list: &TeamList) -> AppResult<()> {
    let nodes: Vec<Uuid> = list
        .doc()
        .map(|doc| doc.nodes.keys().chain(doc.trash.keys()).copied().collect())
        .unwrap_or_default();
    let mut prefs = Prefs::load(vault)?;
    for node in nodes {
        vault.delete_credential(&own_ref(NodeId(node)))?;
        prefs.nodes.remove(&node);
        prefs.recent.remove(&node);
    }
    prefs.nodes.remove(&list.id);
    prefs.save(vault)?;
    usage::forget(vault, list.id)?;
    vault.delete_credential(&sftp_ref(list.id))?;
    vault.delete_credential(&seen_ref(list.id))?;
    vault.delete_credential(&list_ref(list.id))?;
    Ok(())
}

/// What a person sets for a team host or folder themselves.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NodePrefs {
    /// In the favourites.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub favorite: bool,
    /// Colour mark.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Folder is open.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub expanded: bool,
}

/// Personal settings of all team hosts.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// By node.
    pub nodes: BTreeMap<Uuid, NodePrefs>,
    /// Last connections, Unix milliseconds.
    pub recent: BTreeMap<Uuid, i64>,
}

impl Prefs {
    /// Read them; works while the vault is locked.
    pub fn load(vault: &Vault) -> AppResult<Self> {
        Ok(vault
            .get_value(PREFS_KV)?
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default())
    }

    /// Store them.
    pub fn save(&self, vault: &Vault) -> AppResult<()> {
        let json = serde_json::to_string(self).map_err(|_| AppError::Invalid("prefs".into()))?;
        Ok(vault.set_value(PREFS_KV, &json)?)
    }

    /// Change the settings of one node.
    pub fn change(vault: &Vault, node: NodeId, f: impl FnOnce(&mut NodePrefs)) -> AppResult<()> {
        let mut prefs = Self::load(vault)?;
        let entry = prefs.nodes.entry(node.0).or_default();
        f(entry);
        if *entry == NodePrefs::default() {
            prefs.nodes.remove(&node.0);
        }
        prefs.save(vault)
    }

    /// Remember a connection to a team host.
    pub fn connected(vault: &Vault, node: NodeId, at_ms: i64) -> AppResult<()> {
        let mut prefs = Self::load(vault)?;
        prefs.recent.insert(node.0, at_ms);
        while prefs.recent.len() > MAX_RECENT {
            let oldest = prefs.recent.iter().min_by_key(|(_, at)| **at);
            let Some(id) = oldest.map(|(id, _)| *id) else {
                break;
            };
            prefs.recent.remove(&id);
        }
        prefs.save(vault)
    }
}

/// A host of a team in a [`FullTree`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamHost {
    /// The list it is from.
    pub list: Uuid,
    /// How it is logged in to.
    pub login: TeamLogin,
}

/// The personal tree and the team lists together. Never saved.
#[derive(Debug, Clone)]
pub struct FullTree {
    tree: ConnectionTree,
    hosts: BTreeMap<NodeId, TeamHost>,
    lists: Vec<TeamList>,
    /// Folders standing for the lists.
    pub team_roots: Vec<NodeId>,
}

impl Deref for FullTree {
    type Target = ConnectionTree;

    fn deref(&self) -> &ConnectionTree {
        &self.tree
    }
}

impl FullTree {
    /// Whether `id` logs in with a domain password over RDP, which must not go
    /// to a page of the same computer.
    pub fn keeps_password(&self, id: NodeId) -> bool {
        let domain = |host: &TeamHost| matches!(host.login, TeamLogin::Domain { .. });
        self.team_host(id).is_some_and(domain)
            && self
                .resolve_settings(id)
                .is_ok_and(|resolved| resolved.protocol == Protocol::Rdp)
    }

    /// Team data of a node; `None` for a personal one and for folders.
    pub fn team_host(&self, id: NodeId) -> Option<&TeamHost> {
        self.hosts.get(&id)
    }

    /// One of the lists.
    pub fn list(&self, id: Uuid) -> Option<&TeamList> {
        self.lists.iter().find(|list| list.id == id)
    }

    /// Effective login of a connection, personal or of a team.
    pub fn login(&self, vault: &Vault, id: NodeId) -> AppResult<Login> {
        match self.hosts.get(&id) {
            Some(host) => team_login(vault, self, id, host),
            None => node_login(vault, &self.tree, id),
        }
    }
}

/// Load the personal tree and add the team lists.
pub fn full_tree(vault: &Vault) -> AppResult<FullTree> {
    let tree = vault.load_tree()?;
    combine(tree, load_lists(vault)?, &Prefs::load(vault)?)
}

/// Put the lists beside the nodes of `tree`.
pub fn combine(tree: ConnectionTree, lists: Vec<TeamList>, prefs: &Prefs) -> AppResult<FullTree> {
    let mut full = FullTree {
        hosts: BTreeMap::new(),
        team_roots: Vec::new(),
        lists: Vec::new(),
        tree,
    };
    let mut used: BTreeSet<NodeId> = full.tree.nodes().map(|node| node.id).collect();
    let mut nodes: Vec<Node> = Vec::new();
    for list in &lists {
        let Some(doc) = list.doc() else { continue };
        let root = NodeId(list.id);
        let branch = doc.to_nodes(root);
        // Ids are random. One that is taken would put the login of one host
        // before another: then the list is not shown at all.
        if branch.iter().any(|node| used.contains(&node.id)) {
            tracing::warn!("team list {} uses ids that are taken", list.id);
            continue;
        }
        for mut node in branch {
            used.insert(node.id);
            if !node.is_folder() {
                let login = doc.login_of(node.id.0);
                full.hosts.insert(
                    node.id,
                    TeamHost {
                        list: list.id,
                        login,
                    },
                );
            }
            let own = prefs.nodes.get(&node.id.0);
            if let Some(own) = own {
                node.is_favorite = own.favorite;
                if let Some(color) = own.color.as_deref().and_then(normalize_color) {
                    node.settings_mut().color = Inheritable::Value(Some(color));
                }
            }
            if let NodeKind::Folder(folder) = &mut node.kind {
                folder.expanded = own.is_some_and(|own| own.expanded);
            }
            nodes.push(node);
        }
        full.team_roots.push(root);
    }
    if !nodes.is_empty() {
        let mut roots = full.tree.roots().to_vec();
        roots.extend(&full.team_roots);
        nodes.extend(full.tree.nodes().cloned());
        full.tree = ConnectionTree::from_parts(full.tree.defaults().clone(), roots, nodes)?;
    }
    full.lists = lists;
    Ok(full)
}

/// A login this person has stored for a team host.
#[derive(Clone, Default, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct OwnLogin {
    /// User name; empty = the one the list suggests.
    pub username: String,
    /// Password, or passphrase of the key file.
    pub password: String,
    /// Key file for SSH.
    pub key_path: Option<String>,
    /// Address it was stored for.
    address: String,
}

impl OwnLogin {
    /// `stored` with what was typed at the connect prompt.
    pub fn typed(typed: TypedLogin, stored: Option<Self>) -> Self {
        let mut login = stored.unwrap_or_default();
        if let Some(username) = typed.username {
            login.username = username;
        }
        if let Some(password) = typed.password {
            login.password = password;
        }
        login
    }
}

/// The address a stored login of this host was used for before, if it is
/// another one now.
pub fn changed_address(vault: &Vault, tree: &FullTree, id: NodeId) -> AppResult<Option<String>> {
    let Some(host) = tree.team_host(id) else {
        return Ok(None);
    };
    let known = match &host.login {
        TeamLogin::Own { .. } => own_login(vault, id)?.map(|own| own.address.clone()),
        TeamLogin::Domain { .. } => seen(vault, host.list)?.remove(&id.0),
        // Whoever may change the address knows this password anyway.
        TeamLogin::Shared { .. } => None,
    };
    let now = used_address(tree, id, &host.login)?;
    Ok(known.filter(|known| *known != now))
}

/// Whether the server itself gets the password. RDP with NLA only proves it.
fn gives_password(tree: &ConnectionTree, id: NodeId) -> AppResult<bool> {
    let resolved = tree.resolve_settings(id)?;
    Ok(match resolved.protocol {
        Protocol::Rdp => resolved.rdp_no_nla,
        protocol => protocol.on_network(),
    })
}

/// Whether the password would be sent where others can read it.
fn is_plain(tree: &ConnectionTree, id: NodeId) -> AppResult<bool> {
    let protocol = tree.resolve_settings(id)?.protocol;
    let host = address(tree, id)?;
    Ok(match protocol {
        Protocol::Vnc | Protocol::Telnet => true,
        Protocol::Web => host.starts_with("http:"),
        _ => false,
    })
}

/// [`address`], and for a domain password also whether RDP gives it away.
fn used_address(tree: &ConnectionTree, id: NodeId, login: &TeamLogin) -> AppResult<String> {
    let mut now = address(tree, id)?;
    let resolved = tree.resolve_settings(id)?;
    if matches!(login, TeamLogin::Domain { .. })
        && resolved.protocol == Protocol::Rdp
        && resolved.rdp_no_nla
    {
        now.push_str(" (no NLA)");
    }
    Ok(now)
}

/// The address the person has to agree to before their domain password goes
/// there for the first time. `None`: nothing to ask, or nothing to send.
pub fn first_use(vault: &Vault, tree: &FullTree, id: NodeId) -> AppResult<Option<String>> {
    let Some(TeamHost {
        list,
        login: login @ TeamLogin::Domain { domain },
    }) = tree.team_host(id)
    else {
        return Ok(None);
    };
    let ready = vault
        .domain_credentials()?
        .iter()
        .any(|entry| entry.has_name(domain));
    if !ready
        || !gives_password(tree, id)?
        || is_plain(tree, id)?
        || seen(vault, *list)?.contains_key(&id.0)
    {
        return Ok(None);
    }
    used_address(tree, id, login).map(Some)
}

/// Address of a host as it is compared.
pub fn address(tree: &ConnectionTree, id: NodeId) -> AppResult<String> {
    let Some(NodeKind::Connection(conn)) = tree.get(id).map(|node| &node.kind) else {
        return Err(AppError::Invalid("node not found".into()));
    };
    let protocol = tree.resolve_settings(id)?.protocol;
    let host = conn.host.trim().to_lowercase();
    Ok(match protocol {
        // As `web_url` reads it: a whole address already has its port.
        Protocol::Web => match conn.effective_port(protocol) {
            443 => host,
            _ if host.contains("://") => host,
            port => format!("{host}:{port}"),
        },
        // One service, one login.
        Protocol::Ssh | Protocol::Sftp => format!("ssh {host}:{}", conn.effective_port(protocol)),
        _ => format!(
            "{} {host}:{}",
            format!("{protocol:?}").to_lowercase(),
            conn.effective_port(protocol)
        ),
    })
}

/// The login stored for a team host.
pub fn own_login(vault: &Vault, id: NodeId) -> AppResult<Option<OwnLogin>> {
    read(vault, &own_ref(id))
}

/// Which hosts have a stored login.
pub fn with_own_login(vault: &Vault) -> AppResult<BTreeSet<String>> {
    let refs = vault.list_credential_refs()?;
    Ok(refs
        .iter()
        .filter_map(|cref| cref.0.strip_prefix("team-login:"))
        .map(str::to_owned)
        .collect())
}

/// Store a login for a team host, bound to the address it has now.
pub fn save_own_login(
    vault: &Vault,
    tree: &FullTree,
    id: NodeId,
    mut login: OwnLogin,
) -> AppResult<()> {
    match tree.team_host(id) {
        Some(TeamHost {
            login: TeamLogin::Own { .. },
            ..
        }) => {}
        // The list says which login counts; another one would never be used.
        _ => return Err(AppError::Invalid("not a host with an own login".into())),
    }
    login.address = address(tree, id)?;
    login.username = login.username.trim().to_owned();
    write(vault, &own_ref(id), &login)
}

/// Remove the login stored for a team host.
pub fn delete_own_login(vault: &Vault, id: NodeId) -> AppResult<()> {
    vault.delete_credential(&own_ref(id))?;
    Ok(())
}

fn seen(vault: &Vault, list: Uuid) -> AppResult<BTreeMap<Uuid, String>> {
    Ok(read(vault, &seen_ref(list))?.unwrap_or_default())
}

/// Accept the address a host of the list has now for this person's password.
pub fn accept_address(vault: &Vault, tree: &FullTree, id: NodeId) -> AppResult<()> {
    let Some(host) = tree.team_host(id) else {
        return Err(AppError::Invalid("not a team host".into()));
    };
    let now = used_address(tree, id, &host.login)?;
    if let Some(mut own) = own_login(vault, id)? {
        own.address = now.clone();
        write(vault, &own_ref(id), &own)?;
    }
    let mut all = seen(vault, host.list)?;
    all.insert(id.0, now);
    write(vault, &seen_ref(host.list), &all)
}

fn changed(old: &str, new: &str) -> AppResult<()> {
    if old == new {
        return Ok(());
    }
    Err(AppError::TeamAddress {
        old: old.to_owned(),
        new: new.to_owned(),
    })
}

/// User name and password of a shared login, if this person may use it now.
fn shared_login(
    vault: &Vault,
    list: &TeamList,
    id: Uuid,
) -> AppResult<(String, SecretString, Secrecy)> {
    let doc = list.doc().ok_or(AppError::TeamNoShared)?;
    let shared = doc.shared.get(&id).ok_or(AppError::TeamNoShared)?;
    let denied = || AppError::TeamNoAccess(shared.name.clone());
    // The key of the person is what keeps these passwords from everybody who
    // gets hold of the vault file.
    if vault.is_passwordless()? {
        return Err(AppError::TeamMasterPassword);
    }
    let me = identity(vault)?.ok_or_else(denied)?;
    if list.shut_out(me.public(), jiff::Timestamp::now().as_second()) {
        return Err(AppError::TeamOffline(doc.policy.offline_days));
    }
    let password = doc
        .open_shared(list.id, &me.keys, id)
        .map_err(|err| match err {
            TeamError::NoAccess => denied(),
            err => err.into(),
        })?;
    let secrecy = match list.is_admin(me.public()) {
        true => Secrecy::HiddenButShown,
        false => Secrecy::Hidden,
    };
    Ok((shared.username.clone(), password, secrecy))
}

/// Login of a team host. Exactly the kind the list names: when it is missing,
/// that is an error and no other login takes its place.
fn team_login(vault: &Vault, tree: &FullTree, id: NodeId, host: &TeamHost) -> AppResult<Login> {
    let mut login = Login::new(tree.resolve_settings(id)?);
    login.resolved.username = None;
    login.resolved.domain = None;
    login.resolved.credential = None;
    login.resolved.ssh_auth = SshAuthMethod::Password;
    // A console cable has no login, whatever the folder around it says.
    if !login.resolved.protocol.on_network() {
        return Ok(login);
    }
    let now = used_address(tree, id, &host.login)?;
    match &host.login {
        TeamLogin::Domain { domain } => {
            let entries = vault.domain_credentials()?;
            let entry = entries.iter().find(|entry| entry.has_name(domain));
            let password = match entry {
                Some(entry) => vault.domain_password(entry.id)?,
                None => None,
            };
            let (Some(entry), Some(password)) = (entry, password) else {
                return Err(AppError::TeamDomain(domain.clone()));
            };
            if is_plain(tree, id)? {
                return Err(AppError::TeamPlain);
            }
            // Whoever changes the list must not collect domain passwords by
            // pointing a known host to a server of their own.
            let mut all = seen(vault, host.list)?;
            match all.get(&id.0) {
                Some(old) => changed(old, &now)?,
                None if gives_password(tree, id)? => return Err(AppError::TeamFirstUse(now)),
                None => {
                    all.insert(id.0, now);
                    write(vault, &seen_ref(host.list), &all)?;
                }
            }
            login.resolved.domain = (!entry.username.contains('@')).then(|| domain.clone());
            login.resolved.username = Some(entry.username.clone());
            login.password = Some(Zeroizing::new(password.expose().to_owned()));
            login.source = Some(PasswordSource::Domain(entry.title().to_owned()));
            login.entry = Some(entry.id);
        }
        TeamLogin::Own { username } => {
            login.resolved.username = username.clone();
            match own_login(vault, id)? {
                Some(own) => {
                    changed(&own.address, &now)?;
                    if !own.username.is_empty() {
                        login.resolved.username = Some(own.username.clone());
                    }
                    if let Some(path) = &own.key_path {
                        login.resolved.ssh_auth = SshAuthMethod::PrivateKey { path: path.clone() };
                    }
                    if !own.password.is_empty() {
                        login.password = Some(Zeroizing::new(own.password.clone()));
                        login.source = Some(PasswordSource::Own);
                    }
                }
                // The person's own device list names the address itself.
                None => own_device_login(vault, tree, &mut login, id)?,
            }
        }
        TeamLogin::Shared { login: shared } => {
            let list = tree.list(host.list).ok_or(AppError::TeamNoShared)?;
            let (username, password, secrecy) = shared_login(vault, list, *shared)?;
            login.resolved.username = Some(username).filter(|name| !name.is_empty());
            login.password = Some(Zeroizing::new(password.expose().to_owned()));
            login.source = list
                .doc()
                .and_then(|doc| doc.shared.get(shared))
                .map(|shared| PasswordSource::Shared(shared.name.clone()));
            login.secrecy = secrecy;
        }
    }
    Ok(login)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::target::{resolve, TargetDto};
    use rustremote_core::protocol::{RdpMode, WebEngine};
    use rustremote_core::{DeviceLogin, DomainCredential, Settings};
    use rustremote_team::sync::Location;
    use rustremote_team::{Member, SharedForm, TeamDoc, TeamNode, TeamNodeKind};

    struct Fixture {
        vault: Vault,
        list: TeamList,
        host: NodeId,
        signer: Keys,
    }

    fn node(host: &str, login: TeamLogin) -> TeamNode {
        TeamNode {
            parent: None,
            order: 1,
            name: "h".into(),
            kind: TeamNodeKind::Host {
                host: host.into(),
                port: None,
                description: None,
            },
            settings: Settings::default(),
            login: Some(login),
            icon: None,
            tags: Vec::new(),
        }
    }

    impl Fixture {
        fn new(login: TeamLogin) -> Self {
            let mut vault = Vault::open_in_memory().unwrap();
            vault.initialize(&SecretString::new("master")).unwrap();
            // Personal defaults that must never be used for a team host.
            let cref = CredentialRef("own:defaults".into());
            vault
                .put_credential(&cref, &SecretString::new("default-pw"))
                .unwrap();
            let mut tree = ConnectionTree::new();
            tree.defaults_mut().username = Inheritable::Value(Some("ahmet".into()));
            tree.defaults_mut().credential = Inheritable::Value(Some(cref));
            vault.save_tree(&tree).unwrap();
            let (signer, id) = (Keys::generate(), Uuid::new_v4());
            let place = Location::Folder { path: "x".into() };
            let fill = |doc: &mut rustremote_team::TeamDoc| {
                doc.nodes.insert(id, node("10.0.0.1", login));
                Ok(())
            };
            let (list, _, _) = TeamList::found("Net", "A", &signer, place, 1, fill).unwrap();
            save_list(&vault, &list).unwrap();
            Self {
                vault,
                list,
                host: NodeId(id),
                signer,
            }
        }

        /// The list says something else about the host now.
        fn change(&mut self, to: TeamNode) {
            let id = self.host.0;
            let place = self.list.location.clone();
            let list = TeamList::found("Net", "A", &self.signer, place, 1, |doc| {
                doc.nodes.insert(id, to);
                Ok(())
            });
            vault_forget(&self.vault, &self.list);
            self.list = list.unwrap().0;
            save_list(&self.vault, &self.list).unwrap();
        }

        fn login(&self) -> AppResult<(Option<String>, Option<String>)> {
            let login = full_tree(&self.vault)?.login(&self.vault, self.host)?;
            Ok((
                login.resolved.username,
                login.password.map(|p| p.to_string()),
            ))
        }
    }

    fn vault_forget(vault: &Vault, list: &TeamList) {
        vault.delete_credential(&list_ref(list.id)).unwrap();
    }

    fn own(username: Option<&str>) -> TeamLogin {
        TeamLogin::Own {
            username: username.map(str::to_owned),
        }
    }

    #[test]
    fn personal_defaults_and_other_logins_never_fill_in() {
        let f = Fixture::new(own(Some("root")));
        assert_eq!(f.login().unwrap(), (Some("root".into()), None));

        let domain = TeamLogin::Domain {
            domain: "FIRMA".into(),
        };
        let mut f = Fixture::new(domain);
        // Also not the entry of another domain, or one for this very address.
        let other = DomainCredential::checked(Uuid::new_v4(), &["SUBE".into()], "x", &[]).unwrap();
        f.vault
            .save_domain_credential(other, Some(&SecretString::new("other")))
            .unwrap();
        let device = DeviceLogin::checked(Uuid::new_v4(), "10.0.0.1", "", None, "root").unwrap();
        f.vault
            .update_device_logins(&[(device, Some(SecretString::new("dev")))], &[])
            .unwrap();
        assert!(matches!(f.login(), Err(AppError::TeamDomain(d)) if d == "FIRMA"));
        let firma =
            DomainCredential::checked(Uuid::new_v4(), &["firma".into()], "ahmet.o", &[]).unwrap();
        f.vault
            .save_domain_credential(firma, Some(&SecretString::new("dom")))
            .unwrap();
        // SSH hands the password to the server: asked before the first time.
        assert!(matches!(f.login(), Err(AppError::TeamFirstUse(at)) if at == "ssh 10.0.0.1:22"));
        accept_address(&f.vault, &full_tree(&f.vault).unwrap(), f.host).unwrap();
        assert_eq!(
            f.login().unwrap(),
            (Some("ahmet.o".into()), Some("dom".into()))
        );
    }

    #[test]
    fn a_password_does_not_follow_a_changed_address() {
        let mut f = Fixture::new(own(None));
        let tree = full_tree(&f.vault).unwrap();
        let typed = TypedLogin {
            username: Some("admin".into()),
            password: Some("mine".into()),
            device: None,
        };
        let login = OwnLogin::typed(typed, None);
        save_own_login(&f.vault, &tree, f.host, login).unwrap();
        let mine = (Some("admin".to_owned()), Some("mine".to_owned()));
        assert_eq!(f.login().unwrap(), mine);

        f.change(node("10.6.6.6", own(None)));
        assert!(matches!(
            f.login(),
            Err(AppError::TeamAddress { old, new })
                if old == "ssh 10.0.0.1:22" && new == "ssh 10.6.6.6:22"
        ));
        accept_address(&f.vault, &full_tree(&f.vault).unwrap(), f.host).unwrap();
        assert_eq!(f.login().unwrap(), mine);
    }

    #[test]
    fn a_password_does_not_follow_a_web_page_to_another_port() {
        let page = |host: &str, port: Option<u16>| {
            let mut node = node(host, own(None));
            node.settings.protocol = Inheritable::Value(Protocol::Web);
            node.kind = TeamNodeKind::Host {
                host: host.into(),
                port,
                description: None,
            };
            node
        };
        let mut f = Fixture::new(own(None));
        f.change(page("10.0.0.1", None));
        let typed = TypedLogin {
            username: Some("admin".into()),
            password: Some("mine".into()),
            device: None,
        };
        let login = OwnLogin::typed(typed, None);
        save_own_login(&f.vault, &full_tree(&f.vault).unwrap(), f.host, login).unwrap();
        // The usual port, written out, is the same page.
        f.change(page("10.0.0.1", Some(443)));
        assert!(f.login().is_ok());

        f.change(page("10.0.0.1", Some(8443)));
        assert!(matches!(
            f.login(),
            Err(AppError::TeamAddress { old, new }) if old == "10.0.0.1" && new == "10.0.0.1:8443"
        ));
        // In a whole address the port field does not count.
        let address = |f: &Fixture| address(&full_tree(&f.vault).unwrap(), f.host).unwrap();
        f.change(page("https://10.0.0.1:9443", Some(8443)));
        assert_eq!(address(&f), "https://10.0.0.1:9443");
    }

    #[test]
    fn a_serial_port_of_a_list_needs_no_login() {
        let login = TeamLogin::Domain {
            domain: "corp".into(),
        };
        let mut console = node("COM3", login.clone());
        console.settings.protocol = Inheritable::Value(Protocol::Serial);
        let mut fixture = Fixture::new(login);
        assert!(matches!(fixture.login(), Err(AppError::TeamDomain(_))));
        fixture.change(console);
        assert_eq!(fixture.login().unwrap(), (None, None));
    }

    #[test]
    fn a_domain_password_does_not_follow_either() {
        let domain = || TeamLogin::Domain {
            domain: "FIRMA".into(),
        };
        let mut f = Fixture::new(domain());
        let firma = DomainCredential::checked(Uuid::new_v4(), &["FIRMA".into()], "a", &[]).unwrap();
        f.vault
            .save_domain_credential(firma, Some(&SecretString::new("dom")))
            .unwrap();
        accept_address(&f.vault, &full_tree(&f.vault).unwrap(), f.host).unwrap();
        assert!(f.login().is_ok());
        assert!(f.login().is_ok());
        let (old, id) = (f.list.id, f.host.0);
        f.change(node("10.6.6.6", domain()));
        // Same list as far as the vault is concerned.
        let known = BTreeMap::from([(id, "ssh 10.0.0.1:22".to_owned())]);
        write(&f.vault, &seen_ref(f.list.id), &known).unwrap();
        assert_ne!(old, f.list.id);
        assert!(matches!(f.login(), Err(AppError::TeamAddress { .. })));
    }

    #[test]
    fn a_domain_password_is_given_away_only_after_a_question() {
        let host = |protocol: Protocol, address: &str, no_nla: bool| {
            let mut node = node(
                address,
                TeamLogin::Domain {
                    domain: "FIRMA".into(),
                },
            );
            node.settings.protocol = Inheritable::Value(protocol);
            node.settings.rdp_no_nla = Inheritable::Value(no_nla);
            node
        };
        let mut f = Fixture::new(own(None));
        let firma = DomainCredential::checked(Uuid::new_v4(), &["FIRMA".into()], "a", &[]).unwrap();
        f.vault
            .save_domain_credential(firma, Some(&SecretString::new("dom")))
            .unwrap();
        let first = |f: &Fixture| first_use(&f.vault, &full_tree(&f.vault).unwrap(), f.host);
        for (protocol, address) in [
            (Protocol::Vnc, "10.0.0.1"),
            (Protocol::Web, "http://10.0.0.1"),
            (Protocol::Web, "HTTP://10.0.0.1"),
        ] {
            f.change(host(protocol, address, false));
            assert!(matches!(f.login(), Err(AppError::TeamPlain)), "{address}");
            assert_eq!(first(&f).unwrap(), None);
        }
        f.change(host(Protocol::Web, "10.0.0.1", false));
        assert!(matches!(f.login(), Err(AppError::TeamFirstUse(_))));
        f.change(host(Protocol::Rdp, "10.0.0.1", true));
        let asked = "rdp 10.0.0.1:3389 (no NLA)";
        assert_eq!(first(&f).unwrap().as_deref(), Some(asked));
        accept_address(&f.vault, &full_tree(&f.vault).unwrap(), f.host).unwrap();
        assert!(f.login().is_ok());
        assert_eq!(first(&f).unwrap(), None);

        // With NLA nothing is asked, but turning it off later is a change.
        f.change(host(Protocol::Rdp, "10.0.0.1", false));
        assert_eq!(first(&f).unwrap(), None);
        assert!(f.login().is_ok());
        let known = seen(&f.vault, f.list.id).unwrap();
        f.change(host(Protocol::Rdp, "10.0.0.1", true));
        write(&f.vault, &seen_ref(f.list.id), &known).unwrap();
        assert!(matches!(f.login(), Err(AppError::TeamAddress { new, .. }) if new == asked));

        // Nor does a page of the computer get what RDP keeps to itself.
        let mut page = host(Protocol::Rdp, "10.0.0.1", false);
        page.settings.management = Inheritable::Value(Some("https://10.0.0.1".into()));
        f.change(page);
        let id = f.host.to_string();
        let page = TargetDto::Node {
            id,
            management: true,
        };
        assert!(resolve(&f.vault, page).unwrap().password.is_none());
    }

    #[test]
    fn the_personal_tree_and_backup_stay_free_of_team_data() {
        let mut f = Fixture::new(own(None));
        assert_eq!(full_tree(&f.vault).unwrap().len(), 2);
        assert!(f.vault.load_tree().unwrap().is_empty());
        let payload = serde_json::to_string(&f.vault.backup_payload().unwrap()).unwrap();
        assert!(!payload.contains("10.0.0.1"));
        f.vault.lock();
        // The host list is encrypted, so there is none while locked.
        assert!(full_tree(&f.vault).is_err());
        assert!(identity(&f.vault).unwrap().is_none());
    }

    #[test]
    fn a_key_needs_a_master_password() {
        let mut vault = Vault::open_in_memory().unwrap();
        vault.initialize_passwordless().unwrap();
        assert!(matches!(
            need_identity(&vault, "A"),
            Err(AppError::TeamMasterPassword)
        ));
        let password = SecretString::new("pw");
        vault.set_password_from_passwordless(&password).unwrap();
        let made = need_identity(&vault, " A ").unwrap();
        assert_eq!(made.name, "A");
        assert_eq!(need_identity(&vault, "B").unwrap().keys, made.keys);
        assert!(vault.remove_password(&password).is_err());
    }

    /// A list with the shared login "iDRAC" of the group "Donanım" on its only
    /// host. The vault is that of a member who is in the group if `inside`.
    fn with_shared(inside: bool, member: &Keys) -> Fixture {
        let mut f = Fixture::new(own(None));
        let (group, login) = (Uuid::new_v4(), Uuid::new_v4());
        let host = f.host.0;
        let list = f.list.id;
        let change = |doc: &mut TeamDoc| {
            let (name, since) = ("Ali".to_owned(), 1);
            let person = member.public();
            doc.members.insert(person, Member { name, since });
            doc.cards.insert(person, member.card()?);
            doc.put_group(group, "Donanım")?;
            let form = SharedForm {
                group,
                name: "iDRAC".into(),
                username: "root".into(),
                password: Some(SecretString::new("calvin")),
            };
            doc.put_shared(list, &f.signer, login, form, "A", 1)?;
            if inside {
                doc.set_groups(person, &[group].into())?;
            }
            doc.nodes
                .insert(host, node("10.0.0.1", TeamLogin::Shared { login }));
            Ok(())
        };
        let now = jiff::Timestamp::now().as_second();
        f.list = f.list.edit(&f.signer, now, change).unwrap().2;
        f.list.synced_at = Some(now);
        save_list(&f.vault, &f.list).unwrap();
        be(&f.vault, member);
        f
    }

    fn be(vault: &Vault, keys: &Keys) {
        let me = Identity {
            name: "Ali".into(),
            keys: keys.clone(),
        };
        me.save(vault).unwrap();
    }

    fn found(f: &Fixture) -> AppResult<Login> {
        full_tree(&f.vault)?.login(&f.vault, f.host)
    }

    #[test]
    fn a_shared_login_is_used_but_not_shown() {
        let member = Keys::generate();
        let f = with_shared(true, &member);
        let login = found(&f).unwrap();
        assert_eq!(login.resolved.username.as_deref(), Some("root"));
        assert_eq!(
            login.password.as_deref().map(String::as_str),
            Some("calvin")
        );
        assert_eq!(login.source, Some(PasswordSource::Shared("iDRAC".into())));
        assert_eq!(login.secrecy, Secrecy::Hidden);
        // An administrator may look at it, but it does not leave the program.
        be(&f.vault, &f.signer);
        let login = found(&f).unwrap();
        assert_eq!(login.secrecy, Secrecy::HiddenButShown);
        assert!(login.secrecy.is_hidden());
    }

    #[test]
    fn a_shared_login_stays_inside_the_program() {
        let member = Keys::generate();
        let mut f = with_shared(true, &member);
        // The list and an own entry for the page would have it otherwise.
        let mut host = f.list.doc().unwrap().nodes[&f.host.0].clone();
        host.settings.rdp_mode = Inheritable::Value(RdpMode::ExternalMstsc);
        host.settings.web_engine = Inheritable::Value(WebEngine::ExternalChrome);
        host.settings.web_auto_login = Inheritable::Value(false);
        host.settings.management = Inheritable::Value(Some("https://10.0.0.1".into()));
        let id = f.host.0;
        let change = |doc: &mut TeamDoc| {
            doc.nodes.insert(id, host);
            Ok(())
        };
        f.list = f.list.edit(&f.signer, 10, change).unwrap().2;
        f.list.synced_at = Some(jiff::Timestamp::now().as_second());
        save_list(&f.vault, &f.list).unwrap();
        let device = DeviceLogin::checked(Uuid::new_v4(), "10.0.0.1", "", None, "me").unwrap();
        let entry = (device, Some(SecretString::new("mine")));
        f.vault.update_device_logins(&[entry], &[]).unwrap();
        for management in [false, true] {
            let id = f.host.to_string();
            let target = TargetDto::Node { id, management };
            let ep = resolve(&f.vault, target).unwrap();
            assert_eq!(ep.username.as_deref(), Some("root"));
            assert_eq!(ep.password.as_deref().map(String::as_str), Some("calvin"));
            assert_eq!(ep.rdp_mode, RdpMode::EmbeddedNative);
            assert_eq!(ep.web_engine, WebEngine::EmbeddedWebView);
            assert!(ep.hidden && ep.web_auto_login);
            assert!(matches!(ep.not_hidden(), Err(AppError::TeamHidden)));
        }
    }

    #[test]
    fn who_may_not_use_a_shared_login_gets_no_other() {
        let member = Keys::generate();
        let mut f = with_shared(false, &member);
        // An own entry for the address does not take its place.
        let device = DeviceLogin::checked(Uuid::new_v4(), "10.0.0.1", "", None, "root").unwrap();
        let entry = (device, Some(SecretString::new("dev")));
        f.vault.update_device_logins(&[entry], &[]).unwrap();
        assert!(matches!(found(&f), Err(AppError::TeamNoAccess(name)) if name == "iDRAC"));
        be(&f.vault, &Keys::generate());
        assert!(matches!(found(&f), Err(AppError::TeamNoAccess(_))));
        f.vault
            .delete_credential(&CredentialRef(TEAM_IDENTITY.into()))
            .unwrap();
        assert!(matches!(found(&f), Err(AppError::TeamNoAccess(_))));
    }

    #[test]
    fn a_shared_login_needs_a_look_at_the_store_now_and_then() {
        let member = Keys::generate();
        let mut f = with_shared(true, &member);
        assert!(found(&f).is_ok());
        let now = jiff::Timestamp::now().as_second();
        f.list.synced_at = Some(now - 29 * 24 * 60 * 60);
        save_list(&f.vault, &f.list).unwrap();
        assert!(found(&f).is_ok());
        f.list.synced_at = Some(now - 31 * 24 * 60 * 60);
        save_list(&f.vault, &f.list).unwrap();
        assert!(matches!(found(&f), Err(AppError::TeamOffline(30))));
        be(&f.vault, &f.signer);
        assert!(found(&f).is_ok());
    }

    #[test]
    fn old_vaults_get_the_key_for_passwords() {
        let mut vault = Vault::open_in_memory().unwrap();
        vault.initialize(&SecretString::new("master")).unwrap();
        let keys = Keys::generate();
        let cref = CredentialRef(TEAM_IDENTITY.into());
        let old = serde_json::json!({ "name": "A", "sign": keys.sign });
        write(&vault, &cref, &old).unwrap();
        let me = identity(&vault).unwrap().unwrap();
        assert_eq!(me.public(), keys.public());
        // Made once.
        assert_eq!(identity(&vault).unwrap().unwrap().keys, me.keys);
    }

    #[test]
    fn connections_are_noted_only_where_the_list_asks_for_it() {
        let member = Keys::generate();
        let mut f = with_shared(true, &member);
        let note = |f: &Fixture, at: i64| {
            let tree = full_tree(&f.vault).unwrap();
            usage::note(&f.vault, &tree, f.host, at).unwrap();
            usage::due(&f.vault, f.list.id, i64::MAX).unwrap()
        };
        assert!(note(&f, 5).is_empty());
        let on = |doc: &mut TeamDoc| {
            doc.policy.usage_log = true;
            Ok(())
        };
        f.list = f.list.edit(&f.signer, 10, on).unwrap().2;
        save_list(&f.vault, &f.list).unwrap();
        assert_eq!(note(&f, 6), [(f.host.0, 6)]);
        let uses = note(&f, 7);
        // Not at once, but when some time has gone by.
        assert!(usage::due(&f.vault, f.list.id, 8).unwrap().is_empty());
        assert!(!usage::due(&f.vault, f.list.id, 6 + 6 * 3600)
            .unwrap()
            .is_empty());
        let named = usage::named(f.list.doc().unwrap(), &uses);
        assert_eq!((named[1].name.as_str(), named[1].at), ("h", 7));
        usage::reported(&f.vault, f.list.id, &uses[..1]).unwrap();
        assert_eq!(
            usage::due(&f.vault, f.list.id, i64::MAX).unwrap(),
            uses[1..]
        );
        forget_list(&f.vault, &f.list).unwrap();
        assert!(usage::due(&f.vault, f.list.id, i64::MAX)
            .unwrap()
            .is_empty());
        // Nobody the administrators know.
        save_list(&f.vault, &f.list).unwrap();
        be(&f.vault, &Keys::generate());
        assert!(note(&f, 9).is_empty());
    }
}
