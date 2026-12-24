//! Backup of one folder: its hosts, and of everything they share with others
//! only what they log in with. The folders above it come along empty, so the
//! hosts inherit the same settings after a restore.

use std::collections::HashSet;

use rustremote_core::settings::CredentialRef;
use rustremote_core::{
    CommandLibrary, ConnectionTree, Inheritable, NodeId, ResolvedSettings, Settings,
};
use rustremote_storage::backup::{BackupCredential, BackupPayload};
use rustremote_storage::Vault;
use uuid::Uuid;

use crate::commands::node::OWN_CREDENTIAL_PREFIX;
use crate::error::AppResult;
use crate::login::{blank, node_login, LoginStore, PasswordSource};

/// What a backup of `folder` contains. The command vault is not part of it.
///
/// A vault that has default logins of its own cannot take over others. So the
/// hosts that use the default login get it as their own.
pub fn folder_payload(vault: &Vault, folder: NodeId) -> AppResult<BackupPayload> {
    let mut payload = vault.payload_of(
        vault.load_tree()?.branch(folder)?,
        vault.domain_credentials()?,
        vault.device_logins()?,
        CommandLibrary::default(),
    )?;
    let mut tree = payload.tree.clone();
    let above = tree.ancestors(folder)?;

    // Entries of the device and domain lists, by id.
    let mut entries = HashSet::new();
    // Folder above whose password a host uses.
    let mut password_above = None;
    for id in hosts(&tree) {
        let login = node_login(&payload, &tree, id)?;
        entries.extend(login.entry);
        entries.extend(login.choices.iter().map(|entry| entry.id));
        if let Some(PasswordSource::Folder(_)) = login.source {
            let owner = tree.ancestors(id)?.into_iter().rev().find(|id| {
                tree.get(*id)
                    .is_some_and(|n| !n.settings().credential.is_inherit())
            });
            password_above = owner.filter(|id| above.contains(id)).or(password_above);
        }
    }
    let own_passwords = own_default_logins(&payload, &mut tree)?;
    for id in above.into_iter().filter(|id| Some(*id) != password_above) {
        if let Some(node) = tree.get_mut(id) {
            node.settings_mut().credential = Inheritable::Inherit;
        }
    }

    let refs: HashSet<&str> = tree
        .nodes()
        .filter_map(|n| match &n.settings().credential {
            Inheritable::Value(Some(cref)) => Some(cref.0.as_str()),
            _ => None,
        })
        .collect();
    let domains: Vec<_> = payload
        .domain_credentials
        .iter()
        .filter(|entry| entries.contains(&entry.id))
        .cloned()
        .collect();
    let mut credentials = std::mem::take(&mut payload.credentials);
    payload.domain_credentials = domains;
    credentials.retain(|c| refs.contains(c.id.as_str()) || payload.is_domain_password(c));
    credentials.extend(own_passwords);
    payload.credentials = credentials;
    payload
        .device_logins
        .retain(|saved| entries.contains(&saved.entry.id));
    payload.tree = tree;
    Ok(payload)
}

fn hosts(tree: &ConnectionTree) -> Vec<NodeId> {
    let hosts = tree.nodes().filter(|n| !n.is_folder());
    hosts.map(|n| n.id).collect()
}

/// Take the login out of the defaults of `tree` and give it to the hosts that
/// use it. Returns their passwords under the new references.
pub fn own_default_logins(
    store: &impl LoginStore,
    tree: &mut ConnectionTree,
) -> AppResult<Vec<BackupCredential>> {
    let mut defaults = ResolvedSettings::default();
    defaults.apply(tree.defaults());
    let mut own: Vec<(NodeId, Settings)> = Vec::new();
    let mut passwords = Vec::new();
    for node in tree.nodes().filter(|n| !n.is_folder()) {
        let login = node_login(store, tree, node.id)?;
        let mut settings = node.settings().clone();
        match (&login.source, &login.password) {
            // The domain list answers with a user and a domain of its own.
            (Some(PasswordSource::Domain(_)), _) => continue,
            (Some(PasswordSource::Defaults), Some(password)) => {
                let cref = CredentialRef(format!("{OWN_CREDENTIAL_PREFIX}{}", Uuid::new_v4()));
                passwords.push(BackupCredential {
                    id: cref.0.clone(),
                    secret: password.to_string(),
                });
                settings.credential = Inheritable::Value(Some(cref));
            }
            _ => {}
        }
        let folders = tree.ancestors(node.id)?;
        // Set neither by the host nor by a folder, and the default is in use.
        let from_defaults = |field: fn(&Settings) -> &Inheritable<Option<String>>,
                             used: &Option<String>,
                             default: &Option<String>| {
            let named = std::iter::once(&node.id)
                .chain(&folders)
                .filter_map(|id| tree.get(*id))
                .any(|n| matches!(field(n.settings()), Inheritable::Value(v) if !blank(v)));
            !named && !blank(default) && used == default
        };
        let resolved = &login.resolved;
        if from_defaults(|s| &s.username, &resolved.username, &defaults.username) {
            settings.username = Inheritable::Value(defaults.username.clone());
        }
        if from_defaults(|s| &s.domain, &resolved.domain, &defaults.domain) {
            settings.domain = Inheritable::Value(defaults.domain.clone());
        }
        own.push((node.id, settings));
    }
    for (id, settings) in own {
        if let Some(node) = tree.get_mut(id) {
            *node.settings_mut() = settings;
        }
    }
    let shared = tree.defaults_mut();
    shared.username = Inheritable::Inherit;
    shared.domain = Inheritable::Inherit;
    shared.credential = Inheritable::Inherit;
    Ok(passwords)
}

/// Whether every host of a backup would log in as before with the defaults as
/// settings of a folder around everything. There they come before the device
/// and domain lists.
pub fn defaults_fit_a_folder(payload: &BackupPayload) -> AppResult<bool> {
    let mut moved = payload.tree.clone();
    let roots = moved.roots().to_vec();
    let folder = moved.add_folder(None, "")?;
    for id in roots {
        moved.move_node(id, Some(folder), None)?;
    }
    let defaults = std::mem::take(moved.defaults_mut());
    if let Some(node) = moved.get_mut(folder) {
        *node.settings_mut() = defaults;
    }
    for id in hosts(&payload.tree) {
        let before = node_login(payload, &payload.tree, id)?;
        let after = node_login(payload, &moved, id)?;
        let text = |v: &Option<String>| v.clone().filter(|v| !v.trim().is_empty());
        if text(&before.resolved.username) != text(&after.resolved.username)
            || text(&before.resolved.domain) != text(&after.resolved.domain)
            || before.password != after.password
            || before.choices != after.choices
        {
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use rustremote_core::{Connection, DeviceLogin, DomainCredential, Protocol};
    use rustremote_crypto::{KdfParams, SecretString};
    use uuid::Uuid;

    use super::*;
    use crate::commands::import::restore_backup;

    fn vault() -> Vault {
        let mut vault = Vault::open_in_memory().unwrap();
        let params = KdfParams::with_costs(1024, 1, 1, [5; 16]);
        vault
            .initialize_with_params(&SecretString::new("pw"), params)
            .unwrap();
        vault
    }

    fn text(value: &str) -> Inheritable<Option<String>> {
        Inheritable::Value(Some(value.into()))
    }

    fn password(vault: &mut Vault, name: &str) -> Inheritable<Option<CredentialRef>> {
        let cref = CredentialRef(format!("conn:{name}"));
        vault
            .put_credential(&cref, &SecretString::new(format!("{name}-pw")))
            .unwrap();
        Inheritable::Value(Some(cref))
    }

    fn host(tree: &mut ConnectionTree, parent: NodeId, name: &str, address: &str, p: Protocol) {
        let connection = Connection {
            host: address.into(),
            settings: Settings {
                protocol: Inheritable::Value(p),
                ..Settings::default()
            },
            ..Connection::default()
        };
        tree.add_connection(Some(parent), name, connection).unwrap();
    }

    /// Folders Site (with a password) > Linux, Windows and Other.
    fn source() -> Vault {
        let mut vault = vault();
        for (name, user) in [("firma.local", "svc"), ("sube.local", "admin")] {
            let entry =
                DomainCredential::checked(Uuid::new_v4(), &[name.into()], user, &[]).unwrap();
            let secret = SecretString::new(format!("{name}-pw"));
            vault.save_domain_credential(entry, Some(&secret)).unwrap();
        }
        let device = |ip: &str, user: &str| {
            let entry = DeviceLogin::checked(Uuid::new_v4(), ip, "", None, user).unwrap();
            (entry, Some(SecretString::new(format!("{ip}-{user}-pw"))))
        };
        let devices = [
            device("192.0.2.1", "enable"),
            device("192.0.2.2", "a"),
            device("192.0.2.2", "b"),
            device("192.0.2.9", "elsewhere"),
        ];
        vault.update_device_logins(&devices, &[]).unwrap();

        let mut tree = ConnectionTree::new();
        tree.defaults_mut().username = text("root");
        tree.defaults_mut().credential = password(&mut vault, "defaults");
        let site = tree.add_folder(None, "Site").unwrap();
        tree.get_mut(site).unwrap().settings_mut().credential = password(&mut vault, "site");
        let linux = tree.add_folder(Some(site), "Linux").unwrap();
        host(&mut tree, linux, "web", "192.0.2.20", Protocol::Ssh);
        host(&mut tree, linux, "switch", "192.0.2.1", Protocol::Ssh);
        host(&mut tree, linux, "router", "192.0.2.2", Protocol::Ssh);
        let windows = tree.add_folder(None, "Windows").unwrap();
        host(&mut tree, windows, "dc", "dc.firma.local", Protocol::Rdp);
        let other = tree.add_folder(None, "Other").unwrap();
        host(&mut tree, other, "db", "192.0.2.30", Protocol::Ssh);
        tree.get_mut(other).unwrap().settings_mut().domain = text("X");
        vault.save_tree(&tree).unwrap();
        vault
    }

    fn folder(vault: &Vault, name: &str) -> NodeId {
        let tree = vault.load_tree().unwrap();
        let found = tree.nodes().find(|n| n.name == name);
        found.unwrap().id
    }

    fn secrets(payload: &BackupPayload) -> Vec<String> {
        let mut out: Vec<String> = payload
            .credentials
            .iter()
            .map(|c| c.secret.clone())
            .chain(payload.device_logins.iter().map(|d| d.secret.clone()))
            .collect();
        out.sort();
        out
    }

    /// Login of the last host of this name, as "user:password choices".
    fn login(vault: &Vault, name: &str) -> String {
        let tree = vault.load_tree().unwrap();
        // Restored hosts come after those that were here before.
        let mut found = Vec::new();
        let mut stack: Vec<NodeId> = tree.roots().iter().rev().copied().collect();
        while let Some(id) = stack.pop() {
            let node = tree.get(id).unwrap();
            if node.is_folder() {
                stack.extend(tree.children(Some(id)).unwrap().iter().rev());
            } else if node.name == name {
                found.push(id);
            }
        }
        let login = node_login(vault, &tree, *found.last().unwrap()).unwrap();
        let choices: Vec<_> = login.choices.iter().map(|e| e.username.as_str()).collect();
        format!(
            "{}\\{}:{} {choices:?}",
            login.resolved.domain.unwrap_or_default(),
            login.resolved.username.unwrap_or_default(),
            login.password.as_deref().map_or("", String::as_str),
        )
    }

    #[test]
    fn only_what_the_hosts_log_in_with_is_in_the_file() {
        let src = source();
        let payload = folder_payload(&src, folder(&src, "Linux")).unwrap();
        assert_eq!(
            secrets(&payload),
            [
                "192.0.2.1-enable-pw",
                "192.0.2.2-a-pw",
                "192.0.2.2-b-pw",
                "site-pw"
            ]
        );
        assert!(payload.domain_credentials.is_empty());
        assert!(payload.app_settings.is_none());
        let mut names: Vec<_> = payload.tree.nodes().map(|n| n.name.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, ["Linux", "Site", "router", "switch", "web"]);
        assert_eq!(*payload.tree.defaults(), Settings::default());

        let payload = folder_payload(&src, folder(&src, "Windows")).unwrap();
        assert_eq!(secrets(&payload), ["firma.local-pw"]);

        let payload = folder_payload(&src, folder(&src, "Other")).unwrap();
        assert_eq!(secrets(&payload), ["defaults-pw"]);
    }

    #[test]
    fn the_hosts_of_a_folder_log_in_as_before_in_another_vault() {
        let src = source();
        for (name, hosts) in [
            ("Linux", vec!["web", "switch", "router"]),
            ("Windows", vec!["dc"]),
            ("Other", vec!["db"]),
        ] {
            let payload = folder_payload(&src, folder(&src, name)).unwrap();
            // An empty vault, one with other defaults, and the source itself.
            let mut used = vault();
            let mut tree = ConnectionTree::new();
            tree.defaults_mut().username = text("someone");
            tree.defaults_mut().credential = password(&mut used, "theirs");
            let own = tree.add_folder(None, "Own").unwrap();
            host(&mut tree, own, "own", "192.0.2.99", Protocol::Ssh);
            used.save_tree(&tree).unwrap();
            for mut dst in [vault(), used, source()] {
                let report = restore_backup(&mut dst, &payload, "Yedek".into()).unwrap();
                assert_eq!(report.connections, hosts.len());
                assert!(report.warnings.is_empty(), "{:?}", report.warnings);
                for host in &hosts {
                    assert_eq!(login(&dst, host), login(&src, host), "{name}: {host}");
                }
            }
        }
        assert_eq!(login(&src, "web"), "\\root:site-pw []");
        assert_eq!(login(&src, "router"), "\\: [\"a\", \"b\"]");
        assert_eq!(login(&src, "dc"), "firma.local\\svc:firma.local-pw []");
        assert_eq!(login(&src, "db"), "X\\root:defaults-pw []");
    }

    /// The defaults are different here, so they cannot be taken over.
    #[test]
    fn a_full_backup_logs_in_as_before_in_a_vault_with_other_defaults() {
        let used = || {
            let mut used = vault();
            let mut tree = ConnectionTree::new();
            tree.defaults_mut().username = text("someone");
            tree.defaults_mut().credential = password(&mut used, "theirs");
            let own = tree.add_folder(None, "Own").unwrap();
            host(&mut tree, own, "own", "192.0.2.99", Protocol::Ssh);
            used.save_tree(&tree).unwrap();
            used
        };
        let wrapper = |vault: &Vault| {
            let tree = vault.load_tree().unwrap();
            let node = tree.nodes().find(|n| n.name == "Yedek").unwrap();
            node.settings().clone()
        };
        let src = source();
        let mut dst = used();
        let payload = src.backup_payload().unwrap();
        let report = restore_backup(&mut dst, &payload, "Yedek".into()).unwrap();
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        for host in ["web", "switch", "router", "dc", "db"] {
            assert_eq!(login(&dst, host), login(&src, host), "{host}");
        }
        assert_eq!(login(&dst, "own"), "\\someone:theirs-pw []");
        assert!(wrapper(&dst).credential.is_inherit());

        // Without the lists the folder can hold the login: one place to change it.
        let mut payload = src.backup_payload().unwrap();
        payload.device_logins.clear();
        payload.domain_credentials.clear();
        let mut dst = used();
        restore_backup(&mut dst, &payload, "Yedek".into()).unwrap();
        assert_eq!(login(&dst, "db"), "X\\root:defaults-pw []");
        assert_eq!(wrapper(&dst).username, text("root"));
        assert!(!wrapper(&dst).credential.is_inherit());
    }
}
