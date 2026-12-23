//! Changing the default login together with the hosts and folders that store
//! the same login as their own, e.g. after a restore. A host without a password
//! of its own follows the defaults by itself and is not listed here.

use std::collections::{HashMap, HashSet};

use rustremote_core::settings::CredentialRef;
use rustremote_core::{ConnectionTree, Inheritable, NodeId, Protocol, ResolvedSettings, Settings};
use rustremote_crypto::SecretString;
use rustremote_storage::Vault;
use serde::{Deserialize, Serialize};
use tauri::State;
use uuid::Uuid;

use crate::commands::node::{own_ref, OWN_CREDENTIAL_PREFIX};
use crate::commands::tree::parse_id;
use crate::dto::TreeDto;
use crate::error::{AppError, AppResult};
use crate::login::{blank, node_login, secret, uses_key, PasswordSource};
use crate::state::{with_vault, AppState};

/// The default login as typed in the settings. Has no `Debug` on purpose.
#[derive(Deserialize)]
pub struct DefaultLogin {
    /// User name; empty = none.
    username: Option<String>,
    /// Domain; empty = none.
    domain: Option<String>,
    /// New password; `None` keeps the stored one.
    password: Option<SecretInput>,
}

/// A password from the UI, wiped from memory after use.
#[derive(Deserialize)]
#[serde(from = "String")]
struct SecretInput(SecretString);

impl From<String> for SecretInput {
    fn from(value: String) -> Self {
        Self(SecretString::new(value))
    }
}

/// A host or folder that stores the present default password as its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Carrier {
    /// Node id.
    id: String,
    /// Folders above it, from the outside in.
    path: Vec<String>,
    /// User name it logs in with.
    username: Option<String>,
    /// Hosts that log in with this password: 1 for a host.
    hosts: usize,
    /// Those of them that do so as another user than the default one.
    other_users: usize,
    /// Everything that uses it has the default login: safe to change along.
    same_login: bool,
}

/// Result of [`defaults_login_save`].
#[derive(Debug, Serialize)]
pub struct DefaultLoginSaved {
    /// Updated tree.
    tree: TreeDto,
    /// Hosts and folders that got the new login.
    updated: usize,
}

/// Which hosts and folders store the present default login, and so would keep
/// the old one if the defaults became `login`. Nothing is saved.
#[tauri::command]
pub async fn defaults_login_carriers(
    login: DefaultLogin,
    state: State<'_, AppState>,
) -> AppResult<Vec<Carrier>> {
    with_vault(state.vault_slot(), move |vault| {
        let tree = vault.load_tree()?;
        let change = Change::new(vault, &tree, login)?;
        let found = change.carriers(vault, &tree)?;
        Ok(found.into_iter().map(|(_, c, _)| c).collect())
    })
    .await
}

/// Save the default login, and give it to the listed hosts and folders that
/// store the present one.
#[tauri::command]
pub async fn defaults_login_save(
    login: DefaultLogin,
    update: Vec<String>,
    state: State<'_, AppState>,
) -> AppResult<DefaultLoginSaved> {
    let update = update
        .iter()
        .map(|id| parse_id(id))
        .collect::<AppResult<HashSet<_>>>()?;
    with_vault(state.vault_slot(), move |vault| {
        let (tree, updated) = save(vault, login, &update)?;
        tracing::info!(updated, "default login saved");
        Ok(DefaultLoginSaved {
            tree: TreeDto::from_tree(&tree),
            updated,
        })
    })
    .await
}

/// One of the two text parts of a login.
#[derive(Clone, Copy)]
enum Part {
    User,
    Domain,
}

impl Part {
    fn of(self, settings: &Settings) -> &Inheritable<Option<String>> {
        match self {
            Self::User => &settings.username,
            Self::Domain => &settings.domain,
        }
    }

    fn set(self, settings: &mut Settings, value: &str) {
        let value = Inheritable::Value(Some(value.to_owned()));
        match self {
            Self::User => settings.username = value,
            Self::Domain => settings.domain = value,
        }
    }
}

/// The node itself, then its folders from the inside out.
fn chain(tree: &ConnectionTree, id: NodeId) -> AppResult<Vec<NodeId>> {
    let mut chain = tree.ancestors(id)?;
    chain.push(id);
    chain.reverse();
    Ok(chain)
}

/// The nearest node of `chain` that names a user or domain. Empty values of
/// imported hosts do not count.
fn named(tree: &ConnectionTree, chain: &[NodeId], part: Part) -> Option<(NodeId, String)> {
    chain.iter().find_map(|id| {
        let Inheritable::Value(value) = part.of(tree.get(*id)?.settings()) else {
            return None;
        };
        let value = value.as_deref()?.trim();
        (!value.is_empty()).then(|| (*id, value.to_owned()))
    })
}

fn text(value: Option<String>) -> Option<String> {
    let value = value?.trim().to_owned();
    (!value.is_empty()).then_some(value)
}

/// User and domain an account is known by; `DOMAIN\user` names both.
fn account(username: Option<&str>, domain: Option<&str>) -> (String, String) {
    let (user, domain) = (username.unwrap_or_default(), domain.unwrap_or_default());
    let (within, user) = user.split_once('\\').unwrap_or(("", user));
    let domain = if domain.trim().is_empty() {
        within
    } else {
        domain
    };
    (user.trim().to_owned(), domain.trim().to_owned())
}

/// All nodes, folders before what is in them.
fn in_order(tree: &ConnectionTree) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut stack: Vec<NodeId> = tree.roots().iter().rev().copied().collect();
    while let Some(id) = stack.pop() {
        out.push(id);
        if let Ok(children) = tree.children(Some(id)) {
            stack.extend(children.iter().rev());
        }
    }
    out
}

/// From the present default login to the new one.
struct Change {
    old: ResolvedSettings,
    /// Without one there is nothing a host could store.
    old_password: Option<SecretString>,
    username: Option<String>,
    domain: Option<String>,
    password: Option<SecretString>,
}

impl Change {
    fn new(vault: &Vault, tree: &ConnectionTree, login: DefaultLogin) -> AppResult<Self> {
        let mut old = ResolvedSettings::default();
        old.apply(tree.defaults());
        let old_password = match &old.credential {
            Some(cref) => secret(vault, cref)?.map(|s| SecretString::new(s.as_str())),
            None => None,
        };
        let password = login.password.map(|p| p.0);
        Ok(Self {
            old,
            old_password,
            username: text(login.username),
            domain: text(login.domain),
            password: password.filter(|p| !p.expose().is_empty()),
        })
    }

    /// The new password, if it is another one.
    fn new_password(&self) -> Option<&SecretString> {
        let old = self.old_password.as_ref().map(SecretString::expose);
        self.password.as_ref().filter(|p| Some(p.expose()) != old)
    }

    /// The new user name or domain, if one replaces another. Hosts keep what
    /// they have when the default is added or taken away.
    fn new_text(&self, part: Part) -> Option<&str> {
        let (old, new) = match part {
            Part::User => (&self.old.username, &self.username),
            Part::Domain => (&self.old.domain, &self.domain),
        };
        let new = new.as_deref()?;
        (!blank(old) && old.as_deref().map(str::trim) != Some(new)).then_some(new)
    }

    /// Whether this user is the old default one. A default password without a
    /// user name is for everybody.
    fn is_old(&self, protocol: Protocol, username: Option<&str>, domain: Option<&str>) -> bool {
        if blank(&self.old.username) {
            return true;
        }
        let old = account(self.old.username.as_deref(), self.old.domain.as_deref());
        let (user, domain) = account(username, domain);
        if protocol != Protocol::Rdp {
            // Only Windows logins have a domain.
            return user == old.0;
        }
        user.to_lowercase() == old.0.to_lowercase() && domain.to_lowercase() == old.1.to_lowercase()
    }

    /// Hosts and folders with the old password as their own that this changes,
    /// in the order of the tree, each with the hosts that use the old login.
    fn carriers(
        &self,
        vault: &Vault,
        tree: &ConnectionTree,
    ) -> AppResult<Vec<(NodeId, Carrier, Vec<NodeId>)>> {
        let Some(old_password) = &self.old_password else {
            return Ok(Vec::new());
        };
        let shared = own_ref(tree.defaults());
        let mut holders = Vec::new();
        for id in in_order(tree) {
            let Some(node) = tree.get(id) else { continue };
            // The very entry of the defaults changes with them.
            let cref = match &node.settings().credential {
                Inheritable::Value(Some(cref)) if Some(cref) != shared.as_ref() => cref,
                _ => continue,
            };
            // The passphrase of a key file is no login.
            if uses_key(&tree.resolve_settings(id)?) {
                continue;
            }
            if secret(vault, cref)?.is_some_and(|s| s.as_str() == old_password.expose()) {
                holders.push(id);
            }
        }
        let mut users = self.users(vault, tree, &holders)?;
        let mut found = Vec::new();
        for id in holders {
            let (old, others) = users.remove(&id).unwrap_or_default();
            let chain = chain(tree, id)?;
            let username = named(tree, &chain, Part::User)
                .map(|(_, name)| name)
                .or_else(|| text(self.old.username.clone()));
            let same_login = if old.is_empty() && others == 0 {
                // An empty folder, or one whose hosts all have passwords.
                self.is_old(Protocol::Ssh, username.as_deref(), None)
            } else {
                others == 0
            };
            if self.new_password().is_none()
                && !(same_login && self.renames(tree, id, &chain, &old)?)
            {
                continue;
            }
            let path = chain[1..].iter().rev().filter_map(|id| tree.get(*id));
            let carrier = Carrier {
                id: id.to_string(),
                path: path.map(|n| n.name.clone()).collect(),
                username,
                hosts: old.len() + others,
                other_users: others,
                same_login,
            };
            found.push((id, carrier, old));
        }
        Ok(found)
    }

    /// For each holder of a password the hosts that log in with it: those with
    /// the old default login, and the number of others.
    fn users(
        &self,
        vault: &Vault,
        tree: &ConnectionTree,
        holders: &[NodeId],
    ) -> AppResult<HashMap<NodeId, (Vec<NodeId>, usize)>> {
        let holders: HashSet<NodeId> = holders.iter().copied().collect();
        let mut users: HashMap<NodeId, (Vec<NodeId>, usize)> = HashMap::new();
        for id in in_order(tree) {
            if tree.get(id).is_none_or(|n| n.is_folder()) {
                continue;
            }
            let holder = chain(tree, id)?.into_iter().find(|id| {
                tree.get(*id)
                    .is_some_and(|n| !n.settings().credential.is_inherit())
            });
            let Some(holder) = holder.filter(|id| holders.contains(id)) else {
                continue;
            };
            // The device list goes before the password of a folder.
            let login = node_login(vault, tree, id)?;
            if !matches!(
                login.source,
                Some(PasswordSource::Own | PasswordSource::Folder(_))
            ) {
                continue;
            }
            let r = &login.resolved;
            let (old, others) = users.entry(holder).or_default();
            if self.is_old(r.protocol, r.username.as_deref(), r.domain.as_deref()) {
                old.push(id);
            } else {
                *others += 1;
            }
        }
        Ok(users)
    }

    /// Whether the holder of a password or a host using it names the old user
    /// or domain itself. Others get the new one from the defaults.
    fn renames(
        &self,
        tree: &ConnectionTree,
        holder: NodeId,
        above: &[NodeId],
        hosts: &[NodeId],
    ) -> AppResult<bool> {
        for part in [Part::User, Part::Domain] {
            if self.new_text(part).is_none() {
                continue;
            }
            if named(tree, above, part).is_some_and(|(owner, _)| owner == holder) {
                return Ok(true);
            }
            for host in hosts {
                if self.has_part(tree, *host, part)?
                    && named(tree, &chain(tree, *host)?, part).is_some()
                {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// The domain matters for Windows logins only.
    fn has_part(&self, tree: &ConnectionTree, host: NodeId, part: Part) -> AppResult<bool> {
        Ok(matches!(part, Part::User) || tree.resolve_settings(host)?.protocol == Protocol::Rdp)
    }

    /// Give `hosts`, which use the password of `holder`, the new user name and
    /// domain. A folder that names the old one changes itself if that concerns
    /// no other host; what is left is written to the hosts.
    fn rename(&self, tree: &mut ConnectionTree, holder: NodeId, hosts: &[NodeId]) -> AppResult<()> {
        for part in [Part::User, Part::Domain] {
            let Some(new) = self.new_text(part) else {
                continue;
            };
            let mut concerned = false;
            for id in in_order(tree) {
                if tree.get(id).is_none_or(|n| n.is_folder()) || hosts.contains(&id) {
                    continue;
                }
                let owner = named(tree, &chain(tree, id)?, part).map(|(owner, _)| owner);
                concerned |= owner == Some(holder);
            }
            let names_it = named(tree, &[holder], part).is_some();
            if names_it && !concerned {
                if let Some(node) = tree.get_mut(holder) {
                    part.set(node.settings_mut(), new);
                }
            }
            for host in hosts {
                let now = named(tree, &chain(tree, *host)?, part);
                if now.is_some_and(|(_, name)| name != new) && self.has_part(tree, *host, part)? {
                    if let Some(node) = tree.get_mut(*host) {
                        part.set(node.settings_mut(), new);
                    }
                }
            }
        }
        Ok(())
    }
}

fn new_ref() -> CredentialRef {
    CredentialRef(format!("{OWN_CREDENTIAL_PREFIX}{}", Uuid::new_v4()))
}

/// Save the new default login, for the nodes in `update` too. All or nothing.
fn save(
    vault: &mut Vault,
    login: DefaultLogin,
    update: &HashSet<NodeId>,
) -> AppResult<(ConnectionTree, usize)> {
    let mut tree = vault.load_tree()?;
    let change = Change::new(vault, &tree, login)?;
    let mut carriers = change.carriers(vault, &tree)?;
    carriers.retain(|(id, ..)| update.contains(id));
    // The preview and the vault differ: do not leave some behind unnoticed.
    if carriers.len() != update.len() {
        return Err(AppError::Invalid(
            "the connections have changed in the meantime".into(),
        ));
    }
    let mut refs: HashMap<CredentialRef, usize> = HashMap::new();
    for node in tree.nodes() {
        if let Some(cref) = own_ref(node.settings()) {
            *refs.entry(cref).or_default() += 1;
        }
    }
    let mut secrets = Vec::new();
    if let Some(password) = change.new_password() {
        let defaults = own_ref(tree.defaults()).unwrap_or_else(new_ref);
        secrets.push((defaults.clone(), password.clone()));
        tree.defaults_mut().credential = Inheritable::Value(Some(defaults));
    }
    for (id, _, hosts) in &carriers {
        if let (Some(password), Some(node)) = (change.new_password(), tree.get_mut(*id)) {
            // An entry that others use as well stays as it is for them.
            let cref = own_ref(node.settings())
                .filter(|cref| refs.get(cref) == Some(&1))
                .unwrap_or_else(new_ref);
            secrets.push((cref.clone(), password.clone()));
            node.settings_mut().credential = Inheritable::Value(Some(cref));
        }
        change.rename(&mut tree, *id, hosts)?;
    }
    let defaults = tree.defaults_mut();
    defaults.username = Inheritable::Value(change.username);
    defaults.domain = Inheritable::Value(change.domain);
    vault.save_tree_with_credentials(&tree, &secrets)?;
    Ok((tree, carriers.len()))
}

#[cfg(test)]
mod tests {
    use rustremote_core::protocol::SshAuthMethod;
    use rustremote_core::Connection;

    use super::*;

    struct Fixture {
        vault: Vault,
        tree: ConnectionTree,
    }

    fn value(text: &str) -> Inheritable<Option<String>> {
        Inheritable::Value(Some(text.into()))
    }

    impl Fixture {
        /// Defaults `CORP\root:old`.
        fn new() -> Self {
            let mut vault = Vault::open_in_memory().unwrap();
            vault.initialize(&SecretString::new("master")).unwrap();
            let mut f = Self {
                vault,
                tree: ConnectionTree::new(),
            };
            let password = f.password("old");
            let defaults = f.tree.defaults_mut();
            defaults.username = value("root");
            defaults.domain = value("CORP");
            defaults.credential = password;
            f
        }

        fn password(&mut self, password: &str) -> Inheritable<Option<CredentialRef>> {
            let cref = new_ref();
            let secret = SecretString::new(password);
            self.vault.put_credential(&cref, &secret).unwrap();
            Inheritable::Value(Some(cref))
        }

        fn folder(&mut self, name: &str, user: &str, password: &str) -> NodeId {
            let id = self.tree.add_folder(None, name).unwrap();
            self.set(id, user, password);
            id
        }

        /// Empty texts inherit.
        fn host(
            &mut self,
            parent: Option<NodeId>,
            name: &str,
            protocol: Protocol,
            user: &str,
            password: &str,
        ) -> NodeId {
            let mut connection = Connection {
                host: "192.0.2.1".into(),
                ..Connection::default()
            };
            connection.settings.protocol = Inheritable::Value(protocol);
            let id = self.tree.add_connection(parent, name, connection).unwrap();
            self.set(id, user, password);
            id
        }

        fn set(&mut self, id: NodeId, user: &str, password: &str) {
            let credential = (!password.is_empty()).then(|| self.password(password));
            let settings = self.tree.get_mut(id).unwrap().settings_mut();
            if let Some(credential) = credential {
                settings.credential = credential;
            }
            if !user.is_empty() {
                settings.username = value(user);
            }
        }

        /// "name hosts/others" of all that are found, `*` = the same login.
        fn found(&mut self, user: &str, password: Option<&str>) -> Vec<String> {
            self.vault.save_tree(&self.tree).unwrap();
            let change = Change::new(&self.vault, &self.tree, login(user, "CORP", password));
            let found = change.unwrap().carriers(&self.vault, &self.tree).unwrap();
            let line = |(id, c, _): (NodeId, Carrier, Vec<NodeId>)| {
                let name = &self.tree.get(id).unwrap().name;
                let mark = if c.same_login { "*" } else { "" };
                format!("{name}{mark} {}/{}", c.hosts, c.other_users)
            };
            found.into_iter().map(line).collect()
        }

        fn save(&mut self, new: DefaultLogin, update: &[NodeId]) -> usize {
            self.vault.save_tree(&self.tree).unwrap();
            let update = update.iter().copied().collect();
            let (tree, updated) = save(&mut self.vault, new, &update).unwrap();
            assert_eq!(tree, self.vault.load_tree().unwrap());
            self.tree = tree;
            updated
        }

        /// `domain\user:password` of a host.
        fn login(&self, id: NodeId) -> String {
            let login = node_login(&self.vault, &self.tree, id).unwrap();
            format!(
                "{}\\{}:{}",
                login.resolved.domain.unwrap_or_default(),
                login.resolved.username.unwrap_or_default(),
                login.password.as_deref().map_or("", String::as_str),
            )
        }
    }

    fn login(user: &str, domain: &str, password: Option<&str>) -> DefaultLogin {
        DefaultLogin {
            username: Some(user.into()),
            domain: Some(domain.into()),
            password: password.map(|p| SecretInput(SecretString::new(p))),
        }
    }

    use Protocol::{Rdp, Ssh};

    #[test]
    fn only_nodes_that_store_the_old_password_are_found() {
        let mut f = Fixture::new();
        f.host(None, "follows", Ssh, "", "");
        f.host(None, "own", Ssh, "root", "old");
        f.host(None, "inherits the user", Ssh, "", "old");
        f.host(None, "another user", Ssh, "admin", "old");
        f.host(None, "another password", Ssh, "root", "else");
        f.host(None, "windows", Rdp, "corp\\ROOT", "old");
        let local = f.host(None, "local account", Rdp, "root", "old");
        f.tree.get_mut(local).unwrap().settings_mut().domain = value(".");
        let key = f.host(None, "key file", Ssh, "root", "old");
        f.tree.get_mut(key).unwrap().settings_mut().ssh_auth =
            Inheritable::Value(SshAuthMethod::PrivateKey {
                path: "id_rsa".into(),
            });
        assert_eq!(
            f.found("root", Some("new")),
            [
                "own* 1/0",
                "inherits the user* 1/0",
                "another user 1/1",
                "windows* 1/0",
                "local account 1/1"
            ]
        );
        // Nothing new: nothing to do.
        assert!(f.found("root", Some("old")).is_empty());
        assert!(f.found("root", None).is_empty());
    }

    #[test]
    fn a_folder_counts_the_hosts_that_use_its_password() {
        let mut f = Fixture::new();
        let site = f.folder("site", "root", "old");
        f.host(Some(site), "a", Ssh, "", "");
        f.host(Some(site), "b", Ssh, "", "");
        f.host(Some(site), "has its own", Ssh, "x", "else");
        let mixed = f.folder("mixed", "root", "old");
        f.host(Some(mixed), "c", Ssh, "", "");
        f.host(Some(mixed), "d", Ssh, "admin", "");
        f.folder("empty", "", "old");
        assert_eq!(
            f.found("root", Some("new")),
            ["site* 2/0", "mixed 2/1", "empty* 0/0"]
        );
    }

    #[test]
    fn a_default_password_without_a_user_is_for_everybody() {
        let mut f = Fixture::new();
        f.tree.defaults_mut().username = Inheritable::Value(None);
        f.host(None, "a", Ssh, "root", "old");
        assert_eq!(f.found("", Some("new")), ["a* 1/0"]);
    }

    #[test]
    fn the_chosen_ones_get_the_new_password_and_the_others_keep_theirs() {
        let mut f = Fixture::new();
        let site = f.folder("site", "root", "old");
        let inside = f.host(Some(site), "inside", Ssh, "", "");
        let follows = f.host(None, "follows", Ssh, "", "");
        let own = f.host(None, "own", Ssh, "root", "old");
        let left = f.host(None, "left out", Ssh, "root", "old");
        let admin = f.host(None, "admin", Ssh, "admin", "old");
        // Two nodes with one stored password.
        let twin = f.host(None, "twin", Ssh, "root", "");
        let shared = f.tree.get(own).unwrap().settings().credential.clone();
        f.tree.get_mut(twin).unwrap().settings_mut().credential = shared;

        let updated = f.save(login("root", "CORP", Some("new")), &[site, own, admin]);
        assert_eq!(updated, 3);
        assert_eq!(f.login(inside), "CORP\\root:new");
        assert_eq!(f.login(follows), "CORP\\root:new");
        assert_eq!(f.login(own), "CORP\\root:new");
        assert_eq!(f.login(admin), "CORP\\admin:new");
        assert_eq!(f.login(left), "CORP\\root:old");
        assert_eq!(f.login(twin), "CORP\\root:old");
    }

    #[test]
    fn a_new_user_name_reaches_everything_that_used_the_old_login() {
        let mut f = Fixture::new();
        let site = f.folder("site", "root", "old");
        let inside = f.host(Some(site), "inside", Ssh, "", "");
        let named = f.host(Some(site), "names it too", Ssh, "root", "");
        // Its folder's user name belongs to another password here.
        let mixed = f.folder("mixed", "root", "old");
        let uses = f.host(Some(mixed), "uses it", Ssh, "", "");
        let other = f.host(Some(mixed), "other password", Ssh, "", "else");
        let own = f.host(None, "own", Rdp, "root", "old");
        f.tree.get_mut(own).unwrap().settings_mut().domain = value("CORP");
        let admin = f.host(None, "admin", Ssh, "admin", "old");
        let all = ["site* 2/0", "mixed* 1/0", "own* 1/0"];
        assert_eq!(f.found("ops", None), all);

        f.save(login("ops", "NEW", None), &[site, mixed, own]);
        for id in [inside, named, uses] {
            assert_eq!(f.login(id), "NEW\\ops:old");
        }
        assert_eq!(f.login(own), "NEW\\ops:old");
        assert_eq!(f.login(other), "NEW\\root:else");
        assert_eq!(f.login(admin), "NEW\\admin:old");
        let folder = f.tree.get(site).unwrap().settings();
        assert_eq!(folder.username, value("ops"));
        assert_eq!(
            f.tree.get(mixed).unwrap().settings().username,
            value("root")
        );
    }

    #[test]
    fn nothing_is_saved_when_a_node_is_no_longer_there() {
        let mut f = Fixture::new();
        let own = f.host(None, "own", Ssh, "root", "old");
        f.vault.save_tree(&f.tree).unwrap();
        let update = [own, NodeId::new()].into_iter().collect();
        assert!(save(&mut f.vault, login("root", "", Some("new")), &update).is_err());
        assert_eq!(f.vault.load_tree().unwrap(), f.tree);
        assert_eq!(f.login(own), "CORP\\root:old");
    }

    #[test]
    fn a_first_default_password_changes_no_host() {
        let mut f = Fixture::new();
        f.tree.defaults_mut().credential = Inheritable::Inherit;
        let own = f.host(None, "own", Ssh, "root", "old");
        assert!(f.found("root", Some("new")).is_empty());
        assert_eq!(f.save(login("root", "CORP", Some("new")), &[]), 0);
        assert_eq!(f.login(own), "CORP\\root:old");
        let follows = f.host(None, "follows", Ssh, "", "");
        assert_eq!(f.login(follows), "CORP\\root:new");
    }
}
