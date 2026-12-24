//! Team lists in the vault, and team hosts beside the personal ones.
//!
//! The personal tree never contains a node of a team: every command that changes
//! the tree works on the personal one, so a team host cannot be changed by
//! accident, and the personal backup and export stay free of team data.
//! Commands that only read or connect use [`full_tree`].

pub mod script;
pub mod store;

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Deref;

use rustremote_core::colors::normalize_color;
use rustremote_core::protocol::SshAuthMethod;
use rustremote_core::settings::CredentialRef;
use rustremote_core::{ConnectionTree, Inheritable, Node, NodeId, NodeKind, Protocol};
use rustremote_crypto::SecretString;
use rustremote_storage::vault::TEAM_IDENTITY;
use rustremote_storage::Vault;
use rustremote_team::{SigningSeed, TeamList, TeamLogin};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::error::{AppError, AppResult};
use crate::login::{node_login, own_device_login, Login, PasswordSource};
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

/// Who this person is in their teams. The key never leaves the vault.
#[derive(Clone, Serialize, Deserialize)]
pub struct Identity {
    /// Name others see.
    pub name: String,
    /// Key for signatures.
    pub sign: SigningSeed,
}

/// The identity, if there is one.
pub fn identity(vault: &Vault) -> AppResult<Option<Identity>> {
    if !vault.is_unlocked() {
        return Ok(None);
    }
    read(vault, &CredentialRef(TEAM_IDENTITY.into()))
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
        sign: SigningSeed::generate(),
    };
    write(vault, &CredentialRef(TEAM_IDENTITY.into()), &made)?;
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
    read(vault, &sftp_ref(list))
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
    /// Team data of a node; `None` for a personal one and for folders.
    pub fn team_host(&self, id: NodeId) -> Option<&TeamHost> {
        self.hosts.get(&id)
    }

    /// Effective login of a connection, personal or of a team.
    pub fn login(&self, vault: &Vault, id: NodeId) -> AppResult<Login> {
        match self.hosts.get(&id) {
            Some(host) => team_login(vault, &self.tree, id, host),
            None => node_login(vault, &self.tree, id),
        }
    }
}

/// Load the personal tree and add the team lists.
pub fn full_tree(vault: &Vault) -> AppResult<FullTree> {
    let tree = vault.load_tree()?;
    combine(tree, &load_lists(vault)?, &Prefs::load(vault)?)
}

/// Put the lists beside the nodes of `tree`.
pub fn combine(tree: ConnectionTree, lists: &[TeamList], prefs: &Prefs) -> AppResult<FullTree> {
    let mut full = FullTree {
        hosts: BTreeMap::new(),
        team_roots: Vec::new(),
        tree,
    };
    let mut used: BTreeSet<NodeId> = full.tree.nodes().map(|node| node.id).collect();
    let mut nodes: Vec<Node> = Vec::new();
    for list in lists {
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
    };
    let now = address(tree, id)?;
    Ok(known.filter(|known| *known != now))
}

/// Address of a host as it is compared.
pub fn address(tree: &ConnectionTree, id: NodeId) -> AppResult<String> {
    let Some(NodeKind::Connection(conn)) = tree.get(id).map(|node| &node.kind) else {
        return Err(AppError::Invalid("node not found".into()));
    };
    let protocol = tree.resolve_settings(id)?.protocol;
    let host = conn.host.trim().to_lowercase();
    Ok(match protocol {
        Protocol::Web => host,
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
    let now = address(tree, id)?;
    let Some(host) = tree.team_host(id) else {
        return Err(AppError::Invalid("not a team host".into()));
    };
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

/// Login of a team host. Exactly the kind the list names: when it is missing,
/// that is an error and no other login takes its place.
fn team_login(
    vault: &Vault,
    tree: &ConnectionTree,
    id: NodeId,
    host: &TeamHost,
) -> AppResult<Login> {
    let mut login = Login::new(tree.resolve_settings(id)?);
    login.resolved.username = None;
    login.resolved.domain = None;
    login.resolved.credential = None;
    login.resolved.ssh_auth = SshAuthMethod::Password;
    // A console cable has no login, whatever the folder around it says.
    if !login.resolved.protocol.on_network() {
        return Ok(login);
    }
    let now = address(tree, id)?;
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
            // Whoever changes the list must not collect domain passwords by
            // pointing a known host to a server of their own.
            let mut all = seen(vault, host.list)?;
            match all.get(&id.0) {
                Some(old) => changed(old, &now)?,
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
    }
    Ok(login)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustremote_core::{DeviceLogin, DomainCredential, Settings};
    use rustremote_team::sync::Location;
    use rustremote_team::{TeamNode, TeamNodeKind};

    struct Fixture {
        vault: Vault,
        list: TeamList,
        host: NodeId,
        signer: SigningSeed,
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
            let (signer, id) = (SigningSeed::generate(), Uuid::new_v4());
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
    fn the_personal_tree_and_backup_stay_free_of_team_data() {
        let mut f = Fixture::new(own(None));
        assert_eq!(full_tree(&f.vault).unwrap().len(), 2);
        assert!(f.vault.load_tree().unwrap().is_empty());
        let payload = serde_json::to_string(&f.vault.backup_payload().unwrap()).unwrap();
        assert!(!payload.contains("10.0.0.1"));
        f.vault.lock();
        assert!(full_tree(&f.vault).unwrap().is_empty());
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
        assert_eq!(need_identity(&vault, "B").unwrap().sign, made.sign);
        assert!(vault.remove_password(&password).is_err());
    }
}
