//! Which user, domain and password a saved connection logs in with.
//!
//! Order: the connection's own password, the nearest folder's, for RDP the
//! domain list (Settings > Default credentials), then the tree defaults.

use rustremote_core::domain_credentials::{find_domain_credential, DomainMatch};
use rustremote_core::protocol::SshAuthMethod;
use rustremote_core::settings::CredentialRef;
use rustremote_core::{
    ConnectionTree, Inheritable, NodeId, NodeKind, Protocol, ResolvedSettings, Settings,
};
use rustremote_storage::Vault;
use serde::Serialize;
use zeroize::Zeroizing;

use crate::error::{AppError, AppResult};

/// Where the password of a login comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "name", rename_all = "camelCase")]
pub enum PasswordSource {
    /// Set on the connection itself.
    Own,
    /// Inherited from the named folder.
    Folder(String),
    /// Entry of the domain list with this name.
    Domain(String),
    /// The tree defaults.
    Defaults,
}

/// Why the domain list was not used for an RDP host that names a domain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "domain", rename_all = "camelCase")]
pub enum DomainMiss {
    /// The domain has no entry.
    NoEntry(String),
    /// The entry of this domain is for another user.
    OtherUser(String),
}

/// Effective login of a connection.
pub struct Login {
    /// Settings with the effective user name and domain filled in.
    pub resolved: ResolvedSettings,
    /// Effective password.
    pub password: Option<Zeroizing<String>>,
    /// Where `password` comes from.
    pub source: Option<PasswordSource>,
    /// Set when no own or folder password applies and the list has none either.
    pub miss: Option<DomainMiss>,
}

fn blank(value: &Option<String>) -> bool {
    value.as_deref().is_none_or(|s| s.trim().is_empty())
}

fn secret(vault: &Vault, cref: &CredentialRef) -> AppResult<Option<Zeroizing<String>>> {
    Ok(vault
        .get_credential(cref)?
        .filter(|s| !s.expose().is_empty())
        .map(|s| Zeroizing::new(s.expose().to_owned())))
}

/// Fill an RDP login without a password from the domain list.
fn apply_domain(
    vault: &Vault,
    login: &mut Login,
    domain: Option<&str>,
    username: Option<&str>,
    host: &str,
) -> AppResult<()> {
    if login.resolved.protocol != Protocol::Rdp || login.password.is_some() {
        return Ok(());
    }
    let entries = vault.domain_credentials()?;
    match find_domain_credential(&entries, domain, username, host) {
        DomainMatch::Found { entry, domain } => {
            if let Some(password) = vault.domain_password(entry.id)? {
                login.password = Some(Zeroizing::new(password.expose().to_owned()));
                login.source = Some(PasswordSource::Domain(entry.title().to_owned()));
                login.resolved.username = Some(entry.username.clone());
                login.resolved.domain = domain;
            }
        }
        // Without any entry the feature is not in use: nothing to report.
        DomainMatch::NoEntry(name) if !entries.is_empty() => {
            login.miss = Some(DomainMiss::NoEntry(name));
        }
        DomainMatch::OtherUser(entry) => {
            login.miss = Some(DomainMiss::OtherUser(entry.title().to_owned()));
        }
        DomainMatch::NoEntry(_) | DomainMatch::NoDomain => {}
    }
    Ok(())
}

/// Fill an empty user name, domain or password from the tree defaults
/// (Settings > Default credentials), like mRemoteNG's default credentials.
/// Covers hosts that store an explicit empty value (e.g. imported ones), which
/// normal inheritance does not replace. Key-file passphrases are left alone,
/// and so is a login from the domain list.
fn apply_defaults(vault: &Vault, tree: &ConnectionTree, login: &mut Login) -> AppResult<()> {
    if matches!(login.source, Some(PasswordSource::Domain(_))) {
        return Ok(());
    }
    let mut defaults = ResolvedSettings::default();
    defaults.apply(tree.defaults());
    let resolved = &mut login.resolved;
    if blank(&resolved.username) && !blank(&defaults.username) {
        resolved.username = defaults.username.clone();
    }
    if blank(&resolved.domain) && !blank(&defaults.domain) {
        resolved.domain = defaults.domain.clone();
    }
    let uses_key = matches!(resolved.ssh_auth, SshAuthMethod::PrivateKey { .. })
        && matches!(resolved.protocol, Protocol::Ssh | Protocol::Sftp);
    if login.password.is_none() && !uses_key {
        if let Some(cref) = &defaults.credential {
            login.password = secret(vault, cref)?;
            login.source = login.password.as_ref().map(|_| PasswordSource::Defaults);
        }
    }
    Ok(())
}

/// Effective login of the saved connection `id`.
pub fn node_login(vault: &Vault, tree: &ConnectionTree, id: NodeId) -> AppResult<Login> {
    let node = tree
        .get(id)
        .ok_or(AppError::Invalid("node not found".into()))?;
    let NodeKind::Connection(conn) = &node.kind else {
        return Err(AppError::Invalid("node is a folder".into()));
    };
    // The connection first, then its folders from the inside out. The tree
    // defaults are not among them: the domain list goes before them.
    let mut layers: Vec<(Option<&str>, &Settings)> = vec![(None, node.settings())];
    for folder in tree.ancestors(id)?.into_iter().rev() {
        if let Some(folder) = tree.get(folder) {
            layers.push((Some(&folder.name), folder.settings()));
        }
    }
    let mut login = Login {
        resolved: tree.resolve_settings(id)?,
        password: None,
        source: None,
        miss: None,
    };
    let stored = layers.iter().find_map(|(folder, s)| match &s.credential {
        Inheritable::Value(cref) => Some((*folder, cref.as_ref())),
        Inheritable::Inherit => None,
    });
    if let Some((folder, Some(cref))) = stored {
        login.password = secret(vault, cref)?;
        login.source = login.password.as_ref().map(|_| match folder {
            Some(name) => PasswordSource::Folder(name.to_owned()),
            None => PasswordSource::Own,
        });
    }
    // Imported hosts store empty fields; those do not hide the folder's value.
    let nearest = |field: fn(&Settings) -> &Inheritable<Option<String>>| {
        layers.iter().find_map(|(_, s)| match field(s) {
            Inheritable::Value(value) if !blank(value) => value.as_deref(),
            _ => None,
        })
    };
    let (domain, username) = (nearest(|s| &s.domain), nearest(|s| &s.username));
    apply_domain(vault, &mut login, domain, username, &conn.host)?;
    apply_defaults(vault, tree, &mut login)?;
    Ok(login)
}

/// Login of an unsaved Quick Connect target. `resolved` holds the tree defaults.
pub fn adhoc_login(
    vault: &Vault,
    tree: &ConnectionTree,
    mut resolved: ResolvedSettings,
    host: &str,
    username: Option<&str>,
    password: Option<Zeroizing<String>>,
) -> AppResult<Login> {
    if let Some(user) = username {
        resolved.username = Some(user.to_owned());
    }
    let mut login = Login {
        resolved,
        source: password.as_ref().map(|_| PasswordSource::Own),
        password,
        miss: None,
    };
    apply_domain(vault, &mut login, None, username, host)?;
    apply_defaults(vault, tree, &mut login)?;
    Ok(login)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustremote_core::{Connection, DomainCredential};
    use rustremote_crypto::SecretString;
    use uuid::Uuid;

    struct Fixture {
        vault: Vault,
        tree: ConnectionTree,
        folder: NodeId,
        host: NodeId,
    }

    fn text(value: &str) -> Inheritable<Option<String>> {
        Inheritable::Value(Some(value.into()))
    }

    impl Fixture {
        /// `Bank/srv` over RDP, entries for FIRMA and SUBE, no other passwords.
        fn new(host: &str) -> Self {
            let mut vault = Vault::open_in_memory().unwrap();
            vault.initialize(&SecretString::new("master")).unwrap();
            for (names, user) in [
                (vec!["FIRMA".to_owned(), "firma.local".to_owned()], "svc"),
                (vec!["SUBE".to_owned()], "admin"),
            ] {
                let entry = DomainCredential::checked(Uuid::new_v4(), &names, user, &[]).unwrap();
                let password = SecretString::new(format!("{}-pw", names[0]));
                vault
                    .save_domain_credential(entry, Some(&password))
                    .unwrap();
            }
            let mut tree = ConnectionTree::new();
            let folder = tree.add_folder(None, "Bank").unwrap();
            let settings = Settings {
                protocol: Inheritable::Value(Protocol::Rdp),
                ..Settings::default()
            };
            let connection = Connection {
                host: host.into(),
                settings,
                ..Connection::default()
            };
            let host = tree
                .add_connection(Some(folder), "srv", connection)
                .unwrap();
            Self {
                vault,
                tree,
                folder,
                host,
            }
        }

        fn set(&mut self, id: NodeId) -> &mut Settings {
            self.tree.get_mut(id).unwrap().settings_mut()
        }

        fn password(&mut self, name: &str) -> Inheritable<Option<CredentialRef>> {
            let cref = CredentialRef(name.into());
            let secret = SecretString::new(format!("{name}-pw"));
            self.vault.put_credential(&cref, &secret).unwrap();
            Inheritable::Value(Some(cref))
        }

        /// `domain\user:password source` of the host.
        fn login(&self) -> String {
            let login = node_login(&self.vault, &self.tree, self.host).unwrap();
            format!(
                "{}\\{}:{} {:?} {:?}",
                login.resolved.domain.unwrap_or_default(),
                login.resolved.username.unwrap_or_default(),
                login.password.as_deref().map_or("", String::as_str),
                login.source,
                login.miss,
            )
        }
    }

    #[test]
    fn own_then_folder_then_domain_then_defaults() {
        let mut f = Fixture::new("srv.firma.local");
        let defaults = f.password("defaults");
        f.tree.defaults_mut().credential = defaults;
        f.tree.defaults_mut().username = text("root");
        f.tree.defaults_mut().domain = text("GENEL");
        assert_eq!(
            f.login(),
            "FIRMA\\svc:FIRMA-pw Some(Domain(\"FIRMA\")) None"
        );

        let (folder, host) = (f.folder, f.host);
        f.set(folder).credential = f.password("folder");
        assert_eq!(
            f.login(),
            "GENEL\\root:folder-pw Some(Folder(\"Bank\")) None"
        );
        f.set(host).credential = f.password("own");
        assert_eq!(f.login(), "GENEL\\root:own-pw Some(Own) None");

        // An explicit "no password" (imported hosts) lets the list answer again.
        f.set(host).credential = Inheritable::Value(None);
        assert_eq!(
            f.login(),
            "FIRMA\\svc:FIRMA-pw Some(Domain(\"FIRMA\")) None"
        );

        // Not RDP: a domain password is never sent, the defaults are.
        f.set(host).protocol = Inheritable::Value(Protocol::Vnc);
        assert_eq!(f.login(), "GENEL\\root:defaults-pw Some(Defaults) None");
    }

    #[test]
    fn a_host_with_an_address_takes_the_domain_of_its_folder() {
        let mut f = Fixture::new("192.0.2.7");
        assert_eq!(f.login(), "\\: None None");
        let (folder, host) = (f.folder, f.host);
        f.set(folder).domain = text("sube");
        assert_eq!(f.login(), "sube\\admin:SUBE-pw Some(Domain(\"SUBE\")) None");
        // Like an import: the host has an empty domain of its own.
        f.set(host).domain = Inheritable::Value(None);
        assert_eq!(f.login(), "sube\\admin:SUBE-pw Some(Domain(\"SUBE\")) None");
    }

    #[test]
    fn a_wrong_domain_or_user_never_gets_a_domain_password() {
        let mut f = Fixture::new("srv.firma.local");
        let host = f.host;
        f.set(host).username = text("ayse");
        assert_eq!(f.login(), "\\ayse: None Some(OtherUser(\"FIRMA\"))");
        f.set(host).username = Inheritable::Inherit;
        f.set(host).domain = text("BASKA");
        assert_eq!(f.login(), "BASKA\\: None Some(NoEntry(\"BASKA\"))");
    }

    #[test]
    fn quick_connect_uses_the_domain_list_only_without_a_typed_password() {
        let f = Fixture::new("x");
        let login = |user: Option<&str>, password: Option<&str>| {
            let resolved = ResolvedSettings {
                protocol: Protocol::Rdp,
                ..ResolvedSettings::default()
            };
            let password = password.map(|p| Zeroizing::new(p.to_owned()));
            let host = "srv.firma.local";
            let login = adhoc_login(&f.vault, &f.tree, resolved, host, user, password).unwrap();
            (
                login.resolved.username,
                login.password.map(|p| p.to_string()),
            )
        };
        let some = |s: &str| Some(s.to_owned());
        assert_eq!(login(None, None), (some("svc"), some("FIRMA-pw")));
        assert_eq!(login(Some("SUBE\\admin"), None).1, some("SUBE-pw"));
        assert_eq!(login(Some("ayse"), None), (some("ayse"), None));
        assert_eq!(login(None, Some("typed")), (None, some("typed")));
    }
}
