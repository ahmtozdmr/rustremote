//! Which user, domain and password a saved connection logs in with.
//!
//! Order: the connection's own password, the device password list, the nearest
//! folder's, for RDP the domain list (Settings > Default credentials), then the
//! tree defaults.

use rustremote_core::device_passwords::{find_device_login, DeviceMatch};
use rustremote_core::domain_credentials::{find_domain_credential, DomainMatch};
use rustremote_core::protocol::SshAuthMethod;
use rustremote_core::settings::CredentialRef;
use rustremote_core::{
    ConnectionTree, DeviceLogin, DomainCredential, Inheritable, NodeId, NodeKind, Protocol,
    ResolvedSettings, Settings,
};
use rustremote_crypto::SecretString;
use rustremote_storage::backup::BackupPayload;
use rustremote_storage::Vault;
use serde::Serialize;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::error::{AppError, AppResult};

/// Where the password of a login comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "name", rename_all = "camelCase")]
pub enum PasswordSource {
    /// Set on the connection itself.
    Own,
    /// Entry of the device password list for this address.
    Device(String),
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
    /// Entry of the device or domain list the password is from.
    pub entry: Option<Uuid>,
    /// Set when no own or folder password applies and the list has none either.
    pub miss: Option<DomainMiss>,
    /// Entries of the device list for this address when it cannot decide: there
    /// are several users, or only others than the one set on the connection.
    pub choices: Vec<DeviceLogin>,
}

impl Login {
    fn new(resolved: ResolvedSettings) -> Self {
        Self {
            resolved,
            password: None,
            source: None,
            entry: None,
            miss: None,
            choices: Vec::new(),
        }
    }

    /// Log in with `entry` of the device list: its user and its password.
    pub fn take_device(&mut self, vault: &impl LoginStore, entry: &DeviceLogin) -> AppResult<()> {
        let Some(password) = vault.device_password(entry.id)? else {
            return Ok(());
        };
        self.password = Some(Zeroizing::new(password.expose().to_owned()));
        self.source = Some(PasswordSource::Device(entry.address().to_string()));
        self.entry = Some(entry.id);
        self.choices.clear();
        if !entry.username.is_empty() {
            if entry.username.contains(['\\', '@']) {
                // The user name says where the account is.
                self.resolved.domain = None;
            }
            self.resolved.username = Some(entry.username.clone());
        }
        Ok(())
    }
}

/// Where logins are looked up: the vault, or a backup without a vault.
pub trait LoginStore {
    /// Password behind a reference.
    fn credential(&self, cref: &CredentialRef) -> AppResult<Option<SecretString>>;
    /// The device password list.
    fn device_logins(&self) -> AppResult<Vec<DeviceLogin>>;
    /// Password of an entry of the device list.
    fn device_password(&self, id: Uuid) -> AppResult<Option<SecretString>>;
    /// The domain list.
    fn domain_credentials(&self) -> AppResult<Vec<DomainCredential>>;
    /// Password of an entry of the domain list.
    fn domain_password(&self, id: Uuid) -> AppResult<Option<SecretString>>;
}

impl LoginStore for Vault {
    fn credential(&self, cref: &CredentialRef) -> AppResult<Option<SecretString>> {
        Ok(self.get_credential(cref)?)
    }
    fn device_logins(&self) -> AppResult<Vec<DeviceLogin>> {
        Ok(Vault::device_logins(self)?)
    }
    fn device_password(&self, id: Uuid) -> AppResult<Option<SecretString>> {
        Ok(Vault::device_password(self, id)?)
    }
    fn domain_credentials(&self) -> AppResult<Vec<DomainCredential>> {
        Ok(Vault::domain_credentials(self)?)
    }
    fn domain_password(&self, id: Uuid) -> AppResult<Option<SecretString>> {
        Ok(Vault::domain_password(self, id)?)
    }
}

impl LoginStore for BackupPayload {
    fn credential(&self, cref: &CredentialRef) -> AppResult<Option<SecretString>> {
        let found = self.credentials.iter().find(|c| c.id == cref.0);
        Ok(found.map(|c| SecretString::new(c.secret.as_str())))
    }
    fn device_logins(&self) -> AppResult<Vec<DeviceLogin>> {
        Ok(self.device_logins.iter().map(|d| d.entry.clone()).collect())
    }
    fn device_password(&self, id: Uuid) -> AppResult<Option<SecretString>> {
        let found = self.device_logins.iter().find(|d| d.entry.id == id);
        Ok(found.map(|d| SecretString::new(d.secret.as_str())))
    }
    fn domain_credentials(&self) -> AppResult<Vec<DomainCredential>> {
        Ok(self.domain_credentials.clone())
    }
    fn domain_password(&self, id: Uuid) -> AppResult<Option<SecretString>> {
        Ok(BackupPayload::domain_password(self, id).map(SecretString::new))
    }
}

pub(crate) fn blank(value: &Option<String>) -> bool {
    value.as_deref().is_none_or(|s| s.trim().is_empty())
}

pub(crate) fn secret(
    vault: &impl LoginStore,
    cref: &CredentialRef,
) -> AppResult<Option<Zeroizing<String>>> {
    Ok(vault
        .credential(cref)?
        .filter(|s| !s.expose().is_empty())
        .map(|s| Zeroizing::new(s.expose().to_owned())))
}

pub(crate) fn uses_key(resolved: &ResolvedSettings) -> bool {
    matches!(resolved.ssh_auth, SshAuthMethod::PrivateKey { .. })
        && matches!(resolved.protocol, Protocol::Ssh | Protocol::Sftp)
}

/// Fill a login without a password from the device password list. `username` and
/// `domain` are those of the connection and its folders. Returns whether the
/// search is over: the login is complete, or the person has to choose.
fn apply_device(
    vault: &impl LoginStore,
    tree: &ConnectionTree,
    login: &mut Login,
    domain: Option<&str>,
    username: Option<&str>,
    host: &str,
) -> AppResult<bool> {
    // The password of a device is no passphrase of a key file.
    if login.password.is_some() || uses_key(&login.resolved) {
        return Ok(false);
    }
    let entries = vault.device_logins()?;
    match find_device_login(&entries, host, login.resolved.protocol, username) {
        DeviceMatch::None => Ok(false),
        DeviceMatch::Found(entry) => {
            // A default domain does not belong to the account of a device.
            login.resolved.domain = domain.map(str::to_owned);
            login.take_device(vault, entry)?;
            if blank(&login.resolved.username) {
                // The device only has a password.
                let mut defaults = ResolvedSettings::default();
                defaults.apply(tree.defaults());
                login.resolved.username = defaults.username;
            }
            Ok(login.password.is_some())
        }
        DeviceMatch::Choose(found) => {
            login.choices = found.into_iter().cloned().collect();
            login.resolved.username = None;
            login.resolved.domain = domain.map(str::to_owned);
            Ok(true)
        }
        DeviceMatch::OtherUser(found) => {
            login.choices = found.into_iter().cloned().collect();
            Ok(false)
        }
    }
}

/// Fill an RDP login without a password from the domain list.
fn apply_domain(
    vault: &impl LoginStore,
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
                login.entry = Some(entry.id);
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
/// and so is a login from the domain or the device list.
fn apply_defaults(
    vault: &impl LoginStore,
    tree: &ConnectionTree,
    login: &mut Login,
) -> AppResult<()> {
    if matches!(login.source, Some(PasswordSource::Domain(_))) {
        login.choices.clear();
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
    if login.password.is_none() && !uses_key(resolved) {
        if let Some(cref) = &defaults.credential {
            login.password = secret(vault, cref)?;
            login.source = login.password.as_ref().map(|_| PasswordSource::Defaults);
        }
    }
    if login.password.is_some() {
        login.choices.clear();
    }
    Ok(())
}

/// Effective login of the saved connection `id`.
pub fn node_login(vault: &impl LoginStore, tree: &ConnectionTree, id: NodeId) -> AppResult<Login> {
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
    let mut login = Login::new(tree.resolve_settings(id)?);
    let stored = layers.iter().find_map(|(folder, s)| match &s.credential {
        Inheritable::Value(cref) => Some((*folder, cref.as_ref())),
        Inheritable::Inherit => None,
    });
    // Imported hosts store empty fields; those do not hide the folder's value.
    let nearest = |field: fn(&Settings) -> &Inheritable<Option<String>>| {
        layers.iter().find_map(|(_, s)| match field(s) {
            Inheritable::Value(value) if !blank(value) => value.as_deref(),
            _ => None,
        })
    };
    let (domain, username) = (nearest(|s| &s.domain), nearest(|s| &s.username));
    if let Some((None, Some(cref))) = stored {
        login.password = secret(vault, cref)?;
        login.source = login.password.as_ref().map(|_| PasswordSource::Own);
    }
    if apply_device(vault, tree, &mut login, domain, username, &conn.host)? {
        return Ok(login);
    }
    if let Some((Some(folder), Some(cref))) = stored {
        login.password = secret(vault, cref)?;
        let source = PasswordSource::Folder(folder.to_owned());
        login.source = login.password.as_ref().map(|_| source);
    }
    apply_domain(vault, &mut login, domain, username, &conn.host)?;
    apply_defaults(vault, tree, &mut login)?;
    Ok(login)
}

/// Login of an unsaved Quick Connect target. `resolved` holds the tree defaults.
pub fn adhoc_login(
    vault: &impl LoginStore,
    tree: &ConnectionTree,
    mut resolved: ResolvedSettings,
    host: &str,
    username: Option<&str>,
    password: Option<Zeroizing<String>>,
) -> AppResult<Login> {
    if let Some(user) = username {
        resolved.username = Some(user.to_owned());
    }
    let mut login = Login::new(resolved);
    login.source = password.as_ref().map(|_| PasswordSource::Own);
    login.password = password;
    if apply_device(vault, tree, &mut login, None, username, host)? {
        return Ok(login);
    }
    apply_domain(vault, &mut login, None, username, host)?;
    apply_defaults(vault, tree, &mut login)?;
    Ok(login)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustremote_core::device_passwords::LoginProtocol;
    use rustremote_core::Connection;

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

    impl Fixture {
        /// Add `user` with password `<user>-pw` to the device list.
        fn device(&mut self, ip: &str, protocol: Option<LoginProtocol>, user: &str) -> Uuid {
            let entry = DeviceLogin::checked(Uuid::new_v4(), ip, "", protocol, user).unwrap();
            let id = entry.id;
            let password = SecretString::new(format!("{user}-pw"));
            self.vault
                .update_device_logins(&[(entry, Some(password))], &[])
                .unwrap();
            id
        }
    }

    #[test]
    fn the_device_list_goes_between_own_and_folder_password() {
        let mut f = Fixture::new("192.0.2.7");
        let (folder, host) = (f.folder, f.host);
        f.set(folder).credential = f.password("folder");
        f.tree.defaults_mut().username = text("root");
        f.tree.defaults_mut().domain = text("GENEL");
        f.device("192.0.2.70", None, "other");
        assert_eq!(
            f.login(),
            "GENEL\\root:folder-pw Some(Folder(\"Bank\")) None"
        );
        // The user comes with the password, the default domain does not.
        f.device("192.0.2.7", None, "Administrator");
        assert_eq!(
            f.login(),
            "\\Administrator:Administrator-pw Some(Device(\"192.0.2.7\")) None"
        );
        f.set(host).credential = f.password("own");
        assert_eq!(f.login(), "GENEL\\root:own-pw Some(Own) None");

        // A key file never gets the password of the device as its passphrase.
        f.set(host).credential = Inheritable::Inherit;
        f.set(host).protocol = Inheritable::Value(Protocol::Ssh);
        f.set(host).ssh_auth = Inheritable::Value(SshAuthMethod::PrivateKey {
            path: "id_ed25519".into(),
        });
        assert_eq!(
            f.login(),
            "GENEL\\root:folder-pw Some(Folder(\"Bank\")) None"
        );
    }

    #[test]
    fn with_several_users_no_password_is_picked() {
        let mut f = Fixture::new("192.0.2.7");
        let (folder, host) = (f.folder, f.host);
        f.set(folder).credential = f.password("folder");
        f.tree.defaults_mut().username = text("root");
        f.device("192.0.2.7", Some(LoginProtocol::Rdp), "a");
        let b = f.device("192.0.2.7", Some(LoginProtocol::Rdp), "b");
        f.device("192.0.2.7", Some(LoginProtocol::Web), "web");
        let users = |f: &Fixture| {
            let login = node_login(&f.vault, &f.tree, f.host).unwrap();
            let users: Vec<_> = login.choices.into_iter().map(|e| e.username).collect();
            users.join(",")
        };
        assert_eq!(f.login(), "\\: None None");
        assert_eq!(users(&f), "a,b");
        // The choice is kept as the user of the connection.
        f.set(host).username = text("b");
        assert_eq!(f.login(), "\\b:b-pw Some(Device(\"192.0.2.7\")) None");
        assert_eq!(users(&f), "");
        // Another user: the search goes on, and the list is offered at the end.
        f.set(host).username = text("c");
        assert_eq!(f.login(), "\\c:folder-pw Some(Folder(\"Bank\")) None");
        assert_eq!(users(&f), "");
        f.set(folder).credential = Inheritable::Inherit;
        assert_eq!(users(&f), "a,b");
        // An entry whose password is gone is not used.
        f.set(host).username = text("b");
        f.vault
            .delete_credential(&CredentialRef(format!("device:{b}")))
            .unwrap();
        assert_eq!(f.login(), "\\b: None None");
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
