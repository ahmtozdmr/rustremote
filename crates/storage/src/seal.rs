//! A seal over hosts, trusted server keys and the settings that protect them.
//!
//! Up to 0.3.5 they were plain text in the file, and a few settings still are.
//! Since then `cover` keeps others from reading and writing them, but not from
//! deleting them or putting back an older value of the same place. Somebody who can write to it, but does not know the master password, could
//! point a host to another server and mark that one as trusted. So the vault
//! keeps a list of what this app wrote, encrypted with the master key, and
//! compares it when it is opened.
//!
//! The list is an entry of `credentials`. That needs no new schema version, and
//! older versions leave it alone and encrypt it again with a new password; what
//! they change shows up as a change.
//!
//! Not noticed: a whole file replaced by an older copy of itself, and changes in
//! a vault without a master password. Whoever writes to `nodes`, `tree_defaults`
//! or `known_hosts` has to call `Vault::reseal` in the same transaction.

use std::collections::BTreeMap;

use base64::{engine::general_purpose::STANDARD_NO_PAD, Engine as _};
use rusqlite::{params, Connection, OptionalExtension};
use rustremote_core::AppSettings;
use rustremote_crypto::cipher::{decrypt_secret, encrypt_secret};
use rustremote_crypto::{MasterKey, SecretString};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest as _, Sha256};

use crate::cover::{self, Cover, Stored};
use crate::error::Result;
use crate::vault::{credential_aad, unix_timestamp_secs, DOMAIN_CREDENTIALS_KV};

/// What is sealed together, because it is written together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Part {
    /// Folders, hosts and the default settings.
    Tree,
    /// Keys and certificates of servers.
    KnownHosts,
    /// Domain logins and the settings that protect connections.
    Rest,
}

const PARTS: [Part; 3] = [Part::Tree, Part::KnownHosts, Part::Rest];

impl Part {
    fn id(self) -> &'static str {
        match self {
            Self::Tree => "seal:tree",
            Self::KnownHosts => "seal:known-hosts",
            Self::Rest => "seal:rest",
        }
    }
}

/// What kind of thing changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    /// A host.
    Host,
    /// A folder.
    Folder,
    /// The settings every host starts from.
    Defaults,
    /// The key or certificate a server is recognised by.
    KnownHost,
    /// A domain login.
    Login,
    /// An app setting; the name is its key.
    Setting,
    /// The seal itself is gone or was made with another key.
    Seal,
}

/// What happened to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeHow {
    /// It is new.
    Added,
    /// It is not as it was.
    Changed,
    /// It is gone.
    Removed,
}

/// A difference between the seal and the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Change {
    /// What changed.
    pub kind: ChangeKind,
    /// How.
    pub how: ChangeHow,
    /// Name to show, as it is now if it is still there.
    pub name: String,
    /// What it was, if that can be shown: the address of a host.
    pub was: Option<String>,
    /// What it is now.
    pub now: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Item {
    kind: ChangeKind,
    name: String,
    /// Address of a host, value of a setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shown: Option<String>,
    /// SHA-256 of everything that counts.
    hash: String,
}

type Items = BTreeMap<String, Item>;

impl Item {
    fn new(kind: ChangeKind, name: String, shown: Option<String>, content: &Value) -> Self {
        let mut hash = Sha256::new();
        feed(&mut hash, content);
        Self {
            kind,
            name,
            shown,
            hash: STANDARD_NO_PAD.encode(hash.finalize()),
        }
    }

    /// Something in an encrypted vault that this app did not write.
    fn unreadable(kind: ChangeKind) -> Self {
        Self {
            kind,
            name: String::new(),
            shown: None,
            hash: String::new(),
        }
    }
}

/// Hash JSON independent of the order of its fields and of its spaces. Every
/// value starts with its type and length, so no two give the same bytes.
fn feed(hash: &mut Sha256, value: &Value) {
    fn text(hash: &mut Sha256, tag: u8, text: &str) {
        hash.update([tag]);
        hash.update((text.len() as u64).to_le_bytes());
        hash.update(text.as_bytes());
    }
    match value {
        Value::Null => hash.update(b"0"),
        Value::Bool(on) => hash.update(if *on { b"t" } else { b"f" }),
        Value::Number(number) => text(hash, b'n', &number.to_string()),
        Value::String(string) => text(hash, b's', string),
        Value::Array(list) => {
            hash.update(b"a");
            hash.update((list.len() as u64).to_le_bytes());
            list.iter().for_each(|value| feed(hash, value));
        }
        Value::Object(object) => {
            hash.update(b"o");
            hash.update((object.len() as u64).to_le_bytes());
            let sorted: BTreeMap<&String, &Value> = object.iter().collect();
            for (key, value) in sorted {
                text(hash, b'k', key);
                feed(hash, value);
            }
        }
    }
}

/// Text that is no JSON is sealed as it is.
fn json(text: String) -> Value {
    serde_json::from_str(&text).unwrap_or(Value::String(text))
}

/// Drop the fields that say nothing. Another version may know fewer or more of
/// them; saving a host there must not look like a change.
fn drop_unset(settings: &mut Value) {
    if let Some(settings) = settings.as_object_mut() {
        settings.retain(|_, value| !value.is_null() && value != "inherit");
    }
}

/// Settings whose change could send a password to the wrong server or leave the
/// vault open, by the names the UI has for them.
pub(crate) fn settings(settings: &AppSettings) -> Vec<(&'static str, String)> {
    let security = &settings.security;
    let mut all = vec![
        ("ask_new_host_keys", security.ask_new_host_keys.to_string()),
        (
            "check_rdp_certificates",
            security.check_rdp_certificates.to_string(),
        ),
        ("auto_lock_minutes", security.auto_lock_minutes.to_string()),
        (
            "smb_require_encryption",
            settings.smb.require_encryption.to_string(),
        ),
    ];
    // Only when on, which is what somebody could take away. An older version
    // that opens the vault does not know them and would report a change.
    for (name, on) in [
        ("lock_closes_sessions", security.lock_closes_sessions),
        ("lock_with_windows", security.lock_with_windows),
        ("modern_ssh_only", security.modern_ssh_only),
    ] {
        if on {
            all.push((name, on.to_string()));
        }
    }
    all
}

fn value_of(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT value FROM app_kv WHERE key = ?1",
            params![key],
            |row| row.get(0),
        )
        .optional()?)
}

fn read_tree(conn: &Connection, cover: Cover<'_>) -> Result<Items> {
    let mut items = Items::new();
    let defaults: Option<Stored> = conn
        .query_row("SELECT data FROM tree_defaults WHERE id = 1", [], |row| {
            row.get(0)
        })
        .optional()?;
    if let Some(data) = defaults {
        let item = match cover.get(cover::DEFAULTS_PLACE, &data) {
            Ok(data) => {
                let mut data = json(data);
                drop_unset(&mut data);
                Item::new(ChangeKind::Defaults, String::new(), None, &data)
            }
            Err(_) => Item::unreadable(ChangeKind::Defaults),
        };
        items.insert("defaults".into(), item);
    }
    let mut stmt = conn.prepare("SELECT id, parent_id, name, kind, data FROM nodes")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let (id, parent, kind): (String, Option<String>, String) =
            (row.get(0)?, row.get(1)?, row.get(3)?);
        let what = if kind == "folder" {
            ChangeKind::Folder
        } else {
            ChangeKind::Host
        };
        let name = cover.get(&cover::name_place(&id), &row.get(2)?);
        let data = cover.get(&cover::data_place(&id), &row.get(4)?);
        let (Ok(name), Ok(data)) = (name, data) else {
            items.insert(id, Item::unreadable(what));
            continue;
        };
        let mut data = json(data);
        if let Some(object) = data.as_object_mut() {
            // Opening a folder in the list is no change.
            object.remove("expanded");
            object.retain(|_, value| !value.is_null());
            if let Some(settings) = object.get_mut("settings") {
                drop_unset(settings);
            }
        }
        let host = data.get("host").and_then(Value::as_str).map(str::to_owned);
        let content = serde_json::json!([parent, name, kind, data]);
        items.insert(id, Item::new(what, name, host, &content));
    }
    Ok(items)
}

/// Name of the entry of a server key. The end mark keeps port 22 from also
/// meaning 2222.
pub(crate) fn known_host_item(host: &str, port: i64) -> String {
    format!("{host}:{port}/")
}

fn read_known_hosts(conn: &Connection, cover: Cover<'_>) -> Result<Items> {
    let mut items = Items::new();
    let mut stmt = conn.prepare("SELECT host, port, fingerprint FROM known_hosts")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        // One that cannot be read is missing under its address.
        let Ok(known) = cover.get_known_host(row.get(0)?, row.get(1)?, &row.get(2)?) else {
            continue;
        };
        items.insert(
            known_host_item(&known.host, known.port),
            Item::new(
                ChangeKind::KnownHost,
                format!("{}:{}", known.host, known.port),
                None,
                &Value::String(known.fingerprint),
            ),
        );
    }
    Ok(items)
}

fn read_rest(conn: &Connection, cover: Cover<'_>) -> Result<Items> {
    let mut items = Items::new();
    let stored = value_of(conn, "settings")?;
    // Unreadable settings do not open the vault either way; the app says so.
    let stored: AppSettings = stored
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    for (key, value) in settings(&stored.normalized()) {
        let content = Value::String(value.clone());
        items.insert(
            format!("{SETTINGS}{key}"),
            Item::new(ChangeKind::Setting, key.into(), Some(value), &content),
        );
    }
    // Not read as `DomainCredential`: a field that a later version adds must not
    // look like a change.
    let logins: Vec<Value> = cover
        .private_value(conn, DOMAIN_CREDENTIALS_KV)?
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    for login in logins {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        let user = Some(text(&login["username"]));
        items.insert(
            login_item(&text(&login["id"])),
            Item::new(ChangeKind::Login, text(&login["names"][0]), user, &login),
        );
    }
    Ok(items)
}

/// Name of the entry of a domain login.
pub(crate) fn login_item(id: &str) -> String {
    format!("login:{id}")
}

/// Start of the names of the settings.
pub(crate) const SETTINGS: &str = "setting:";

fn read(conn: &Connection, key: &MasterKey, part: Part) -> Result<Items> {
    let cover = Cover::of(conn, Some(key))?;
    match part {
        Part::Tree => read_tree(conn, cover),
        Part::KnownHosts => read_known_hosts(conn, cover),
        Part::Rest => read_rest(conn, cover),
    }
}

/// Whether this entry of `credentials` belongs to the seal.
pub(crate) fn is_seal(id: &str) -> bool {
    PARTS.iter().any(|part| part.id() == id)
}

/// Whether this vault has a seal. Works while locked.
pub(crate) fn exists(conn: &Connection) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM credentials WHERE id GLOB 'seal:*')";
    Ok(conn.query_row(sql, [], |row| row.get(0))?)
}

/// Take the seal off.
pub(crate) fn remove(conn: &Connection) -> Result<()> {
    if exists(conn)? {
        conn.execute("DELETE FROM credentials WHERE id GLOB 'seal:*'", [])?;
    }
    Ok(())
}

/// Seal `part` as it is in the file now.
pub(crate) fn write(conn: &Connection, key: &MasterKey, part: Part) -> Result<()> {
    store(conn, key, part, &read(conn, key, part)?)
}

/// Seal only the entries of `part` whose name starts with `touched` again. What
/// somebody else changed in the others meanwhile still shows up.
pub(crate) fn update(conn: &Connection, key: &MasterKey, part: Part, touched: &str) -> Result<()> {
    // Without a readable seal there is nothing to update; it is reported the next
    // time the vault is opened.
    let Some(mut items) = load(conn, key, part)? else {
        return Ok(());
    };
    items.retain(|name, _| !name.starts_with(touched));
    items.extend(
        read(conn, key, part)?
            .into_iter()
            .filter(|(name, _)| name.starts_with(touched)),
    );
    store(conn, key, part, &items)
}

fn load(conn: &Connection, key: &MasterKey, part: Part) -> Result<Option<Items>> {
    let blob: Option<Vec<u8>> = conn
        .query_row(
            "SELECT secret FROM credentials WHERE id = ?1",
            params![part.id()],
            |row| row.get(0),
        )
        .optional()?;
    Ok(blob
        .and_then(|blob| decrypt_secret(key, &blob, &credential_aad(part.id())).ok())
        .and_then(|text| serde_json::from_str(text.expose()).ok()))
}

fn store(conn: &Connection, key: &MasterKey, part: Part, items: &Items) -> Result<()> {
    let text = SecretString::new(serde_json::to_string(items)?);
    let blob = encrypt_secret(key, &text, &credential_aad(part.id()))?;
    conn.execute(
        "INSERT INTO credentials (id, secret, updated_at) VALUES (?1, ?2, ?3) \
         ON CONFLICT(id) DO UPDATE SET secret = excluded.secret, updated_at = excluded.updated_at",
        params![part.id(), blob, unix_timestamp_secs()],
    )?;
    Ok(())
}

/// Seal everything as it is in the file now.
pub(crate) fn write_all(conn: &Connection, key: &MasterKey) -> Result<()> {
    PARTS.iter().try_for_each(|part| write(conn, key, *part))
}

/// What is not as it was sealed. `expected`: the vault says that it is sealed,
/// so a missing part was taken off.
pub(crate) fn changes(conn: &Connection, key: &MasterKey, expected: bool) -> Result<Vec<Change>> {
    let mut found = Vec::new();
    let expected = expected || exists(conn)?;
    for part in PARTS {
        match load(conn, key, part)? {
            Some(sealed) => compare(&sealed, read(conn, key, part)?, &mut found),
            None if expected => found.push(Change {
                kind: ChangeKind::Seal,
                how: ChangeHow::Removed,
                name: part.id()["seal:".len()..].into(),
                was: None,
                now: None,
            }),
            None => {}
        }
    }
    Ok(found)
}

fn compare(sealed: &Items, now: Items, found: &mut Vec<Change>) {
    for (key, old) in sealed {
        if !now.contains_key(key) {
            found.push(Change {
                kind: old.kind,
                how: ChangeHow::Removed,
                name: old.name.clone(),
                was: old.shown.clone(),
                now: None,
            });
        }
    }
    for (key, new) in now {
        let old = sealed.get(&key);
        if old.is_some_and(|old| old.hash == new.hash) {
            continue;
        }
        // A setting the version that sealed it did not know.
        if old.is_none() && new.kind == ChangeKind::Setting {
            continue;
        }
        let moved = old.is_none_or(|old| old.shown != new.shown);
        found.push(Change {
            kind: new.kind,
            how: if old.is_some() {
                ChangeHow::Changed
            } else {
                ChangeHow::Added
            },
            name: if new.hash.is_empty() {
                old.map_or_else(|| "?".into(), |old| old.name.clone())
            } else {
                new.name
            },
            was: old.filter(|_| moved).and_then(|old| old.shown.clone()),
            now: new.shown.filter(|_| moved),
        });
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use rustremote_core::inherit::Inheritable;
    use rustremote_core::settings::CredentialRef;
    use rustremote_core::{Connection as Host, ConnectionTree, DomainCredential, NodeId};
    use rustremote_crypto::KdfParams;
    use uuid::Uuid;

    use super::*;
    use crate::error::StorageError;
    use crate::Vault;

    const PASSWORD: &str = "master-pw";

    fn kdf(salt: u8) -> KdfParams {
        KdfParams::with_costs(1024, 1, 1, [salt; 16])
    }

    fn secret(text: &str) -> SecretString {
        SecretString::new(text)
    }

    fn host(host: String) -> Host {
        Host {
            host,
            ..Host::default()
        }
    }

    /// A vault with encrypted hosts.
    fn covered() -> Fixture {
        let mut f = fixture();
        f.vault.encrypt_hosts().unwrap();
        f
    }

    /// A vault of 0.3.5 in a file, and a second connection to it: somebody without the key.
    struct Fixture {
        dir: PathBuf,
        vault: Vault,
        other: Connection,
        host: NodeId,
        login: Uuid,
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn fixture() -> Fixture {
        let dir = std::env::temp_dir().join(format!("rr-seal-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("vault.db");
        let mut vault = Vault::open(&file).unwrap();
        vault
            .initialize_with_params(&secret(PASSWORD), kdf(1))
            .unwrap();
        vault
            .write_covered(vault.master_key().unwrap(), false)
            .unwrap();
        let mut tree = ConnectionTree::new();
        let folder = tree.add_folder(None, "Office").unwrap();
        let host = tree
            .add_connection(Some(folder), "db", host("10.0.0.5".into()))
            .unwrap();
        vault.save_tree(&tree).unwrap();
        vault.trust_host("10.0.0.5", 22, "SHA256:one").unwrap();
        vault.trust_host("10.0.0.5", 2222, "SHA256:two").unwrap();
        let login = Uuid::new_v4();
        let entry = DomainCredential {
            id: login,
            names: vec!["corp".into()],
            username: "admin".into(),
        };
        vault
            .save_domain_credential(entry, Some(&secret("dom")))
            .unwrap();
        let other = Connection::open(&file).unwrap();
        Fixture {
            dir,
            vault,
            other,
            host,
            login,
        }
    }

    impl Fixture {
        /// Lock, let the other one write, open again.
        fn tampered(&mut self, sql: &str) -> Vec<Change> {
            self.vault.lock();
            self.other.execute_batch(sql).unwrap();
            self.reopened()
        }

        fn reopened(&mut self) -> Vec<Change> {
            self.vault.lock();
            self.vault.unlock(&secret(PASSWORD)).unwrap();
            assert_eq!(self.vault.is_unlocked(), self.vault.changes().is_empty());
            self.vault.changes().to_vec()
        }

        fn sealed(&self) -> bool {
            let (_, verifier) = self.vault.load_meta().unwrap().unwrap();
            exists(&self.other).unwrap()
                && rustremote_crypto::is_sealed_verifier(
                    self.vault.master_key().unwrap(),
                    &verifier,
                )
        }

        /// As a version up to 0.3.4 leaves it.
        fn unseal(&mut self) {
            let plain =
                rustremote_crypto::create_key_verifier(self.vault.master_key().unwrap()).unwrap();
            self.other
                .execute("UPDATE vault_meta SET key_verifier = ?1", params![plain])
                .unwrap();
            self.other
                .execute("DELETE FROM credentials WHERE id GLOB 'seal:*'", [])
                .unwrap();
        }
    }

    fn change(kind: ChangeKind, how: ChangeHow, name: &str) -> Change {
        Change {
            kind,
            how,
            name: name.into(),
            was: None,
            now: None,
        }
    }

    const MOVE: &str = "UPDATE nodes SET data = replace(data, '10.0.0.5', '6.6.6.6')";

    #[test]
    fn a_host_that_points_elsewhere_keeps_the_vault_locked_until_accepted() {
        let mut f = fixture();
        assert!(f.sealed());
        assert_eq!(f.reopened(), []);
        let expected = Change {
            was: Some("10.0.0.5".into()),
            now: Some("6.6.6.6".into()),
            ..change(ChangeKind::Host, ChangeHow::Changed, "db")
        };
        assert_eq!(f.tampered(MOVE), std::slice::from_ref(&expected));
        assert!(matches!(
            f.vault.get_credential(&CredentialRef("x".into())),
            Err(StorageError::Locked)
        ));
        // Nothing is forgotten by locking.
        f.vault.lock();
        assert!(f.vault.changes().is_empty());
        assert!(matches!(
            f.vault.accept_changes(),
            Err(StorageError::Locked)
        ));
        assert_eq!(f.reopened(), [expected]);
        f.vault.accept_changes().unwrap();
        assert!(f.vault.is_unlocked());
        assert_eq!(f.reopened(), []);
    }

    #[test]
    fn every_sealed_thing_is_noticed() {
        use ChangeHow::{Added, Changed, Removed};
        use ChangeKind::{Defaults, Folder, KnownHost, Login, Seal};
        let cases = [
            (
                "UPDATE known_hosts SET fingerprint = 'SHA256:evil' WHERE port = 22",
                vec![change(KnownHost, Changed, "10.0.0.5:22")],
            ),
            (
                "INSERT INTO known_hosts VALUES ('6.6.6.6', 22, 'SHA256:evil', 1)",
                vec![change(KnownHost, Added, "6.6.6.6:22")],
            ),
            (
                "DELETE FROM known_hosts WHERE port = 2222",
                vec![change(KnownHost, Removed, "10.0.0.5:2222")],
            ),
            (
                "UPDATE nodes SET name = 'Home' WHERE kind = 'folder'",
                vec![change(Folder, Changed, "Home")],
            ),
            (
                "UPDATE tree_defaults SET data = json_set(data, '$.evil', 1)",
                vec![change(Defaults, Changed, "")],
            ),
            (
                "UPDATE app_kv SET value = replace(value, 'corp', 'evil') \
                 WHERE key = 'domain_credentials'",
                vec![change(Login, Changed, "evil")],
            ),
            (
                "DELETE FROM credentials WHERE id = 'seal:known-hosts'",
                vec![change(Seal, Removed, "known-hosts")],
            ),
            (
                "UPDATE credentials SET secret = x'0102' WHERE id = 'seal:tree'",
                vec![change(Seal, Removed, "tree")],
            ),
            (
                "DELETE FROM credentials WHERE id GLOB 'seal:*'",
                ["tree", "known-hosts", "rest"]
                    .map(|name| change(Seal, Removed, name))
                    .to_vec(),
            ),
        ];
        for (sql, expected) in cases {
            assert_eq!(fixture().tampered(sql), expected, "{sql}");
        }
    }

    #[test]
    fn newer_settings_are_only_sealed_when_they_are_on() {
        let names = |settings: &AppSettings| -> Vec<_> {
            super::settings(settings)
                .into_iter()
                .map(|(name, _)| name)
                .collect()
        };
        let mut settings = AppSettings::default();
        let off = names(&settings);
        settings.security.modern_ssh_only = true;
        settings.security.lock_closes_sessions = true;
        for name in ["modern_ssh_only", "lock_closes_sessions"] {
            assert!(!off.contains(&name) && names(&settings).contains(&name));
        }

        // Taking it away is noticed, the person's own change is not.
        let mut f = fixture();
        f.vault.save_app_settings(settings).unwrap();
        assert_eq!(f.reopened(), []);
        let sql = "UPDATE app_kv SET value = replace(value, '\"lock_closes_sessions\":true', '\"lock_closes_sessions\":false')";
        assert_eq!(f.tampered(sql)[0].name, "lock_closes_sessions");
        let mut f = fixture();
        let mut modern = AppSettings::default();
        modern.security.modern_ssh_only = true;
        f.vault.save_app_settings(modern).unwrap();
        assert_eq!(f.reopened(), []);
        let sql = "UPDATE app_kv SET value = replace(value, '\"modern_ssh_only\":true', '\"modern_ssh_only\":false')";
        assert_eq!(f.tampered(sql)[0].name, "modern_ssh_only");
        let mut f = fixture();
        f.vault.save_app_settings(AppSettings::default()).unwrap();
        assert_eq!(f.reopened(), []);
    }

    #[test]
    fn settings_that_protect_connections_are_noticed_and_others_are_not() {
        let mut f = fixture();
        let mut settings = AppSettings::default();
        settings.security.ask_new_host_keys = true;
        f.vault.save_app_settings(settings.clone()).unwrap();
        assert_eq!(f.reopened(), []);
        let mut evil = settings.clone();
        evil.security.ask_new_host_keys = false;
        let sql = format!(
            "UPDATE app_kv SET value = '{}' WHERE key = 'settings'",
            serde_json::to_string(&evil).unwrap()
        );
        let expected = Change {
            was: Some("true".into()),
            now: Some("false".into()),
            ..change(ChangeKind::Setting, ChangeHow::Changed, "ask_new_host_keys")
        };
        assert_eq!(f.tampered(&sql), [expected]);
        // Saving while it waits must not seal it, nor work for what is sealed.
        assert!(matches!(
            f.vault.save_app_settings(settings.clone()),
            Err(StorageError::Locked)
        ));
        f.vault.accept_changes().unwrap();
        f.vault.lock();
        // The language is chosen on the lock screen.
        evil.general.language = Some("tr".into());
        f.vault.save_app_settings(evil).unwrap();
        assert!(matches!(
            f.vault.save_app_settings(settings),
            Err(StorageError::Locked)
        ));
        assert_eq!(f.reopened(), []);
    }

    #[test]
    fn normal_use_never_raises_the_alarm() {
        normal_use(fixture(), false);
        normal_use(covered(), true);
    }

    fn normal_use(mut f: Fixture, on: bool) {
        assert_eq!(f.vault.hosts_encrypted().unwrap(), on);
        let mut tree = f.vault.load_tree().unwrap();
        let folder = tree.add_folder(None, "New").unwrap();
        tree.defaults_mut().username = Inheritable::Value(Some("root".into()));
        f.vault.save_tree(&tree).unwrap();
        assert_eq!(f.reopened(), []);
        f.vault.set_expanded(&[folder], true).unwrap();
        assert_eq!(f.reopened(), []);
        f.vault.set_expanded(&[folder], false).unwrap();
        f.vault.record_recent(f.host).unwrap();
        f.vault.forget_host("10.0.0.5", 22).unwrap();
        f.vault.trust_host("SRV", 22, "SHA256:three").unwrap();
        f.vault.trust_host("10.0.0.5", 2222, "SHA256:x").unwrap();
        assert_eq!(f.reopened(), []);
        f.vault.delete_domain_credential(f.login).unwrap();
        f.vault
            .put_credential(&CredentialRef("c".into()), &secret("p"))
            .unwrap();
        assert_eq!(f.reopened(), []);
        assert_eq!(f.vault.list_credential_refs().unwrap().len(), 1);
        // While locked nothing sealed can be written.
        f.vault.lock();
        assert!(matches!(
            f.vault.save_tree(&tree),
            Err(StorageError::Locked)
        ));
        assert!(matches!(
            f.vault.trust_host("a", 22, "SHA256:a"),
            Err(StorageError::Locked)
        ));
        assert_eq!(f.vault.known_host("a", 22).is_err(), on);
        assert_eq!(f.reopened(), []);
        let of = |port| f.vault.known_host("srv", port).unwrap();
        assert_eq!((of(22), of(2222)), (Some("SHA256:three".into()), None));
        assert_eq!(
            f.vault.load_tree().unwrap().roots().len(),
            tree.roots().len()
        );
        assert_eq!(f.vault.hosts_encrypted().unwrap(), on);
    }

    #[test]
    fn a_change_while_the_vault_is_open_is_not_sealed_with_the_next_key() {
        let mut f = fixture();
        f.other
            .execute_batch("UPDATE known_hosts SET fingerprint = 'SHA256:evil' WHERE port = 2222")
            .unwrap();
        f.vault.trust_host("10.0.0.5", 22, "SHA256:new").unwrap();
        let expected = change(ChangeKind::KnownHost, ChangeHow::Changed, "10.0.0.5:2222");
        assert_eq!(f.reopened(), [expected]);
    }

    #[test]
    fn a_vault_of_an_older_version_is_sealed_when_it_is_opened() {
        let mut f = fixture();
        f.unseal();
        assert!(!f.sealed());
        assert_eq!(f.reopened(), []);
        assert!(f.sealed());
        assert_eq!(f.tampered(MOVE).len(), 1);
    }

    #[test]
    fn an_older_version_in_between_is_reported_and_can_be_accepted() {
        let mut f = fixture();
        // It changes the password: every entry of `credentials` gets the new key,
        // the verifier is a plain one.
        let old = f.vault.master_key().unwrap().clone();
        let new = rustremote_crypto::derive_master_key(&secret("newer-pw"), &kdf(2)).unwrap();
        let rows: Vec<(String, Vec<u8>)> = f
            .other
            .prepare("SELECT id, secret FROM credentials")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<std::result::Result<_, _>>()
            .unwrap();
        for (id, blob) in rows {
            let aad = credential_aad(&id);
            let text = decrypt_secret(&old, &blob, &aad).unwrap();
            let blob = encrypt_secret(&new, &text, &aad).unwrap();
            f.other
                .execute(
                    "UPDATE credentials SET secret = ?1 WHERE id = ?2",
                    params![blob, id],
                )
                .unwrap();
        }
        f.other
            .execute(
                "UPDATE vault_meta SET kdf_params = ?1, key_verifier = ?2",
                params![
                    serde_json::to_string(&kdf(2)).unwrap(),
                    rustremote_crypto::create_key_verifier(&new).unwrap()
                ],
            )
            .unwrap();
        f.vault.lock();
        f.vault.unlock(&secret("newer-pw")).unwrap();
        // Only the password: nothing to report, and the mark is back.
        assert!(f.vault.is_unlocked() && f.sealed());
        f.vault.lock();
        f.other.execute_batch(MOVE).unwrap();
        f.vault.unlock(&secret("newer-pw")).unwrap();
        assert_eq!(f.vault.changes().len(), 1);
        f.vault.accept_changes().unwrap();
        assert!(f.sealed());
    }

    #[test]
    fn a_new_password_does_not_hide_a_change() {
        let mut f = fixture();
        let code = f.vault.create_recovery_key_with_params(kdf(3)).unwrap();
        f.vault.lock();
        f.other.execute_batch(MOVE).unwrap();
        f.other
            .execute_batch("UPDATE credentials SET secret = x'00' WHERE id = 'seal:rest'")
            .unwrap();
        f.vault
            .recover_with_key_params(&code, &secret("newer-pw"), kdf(4))
            .unwrap();
        assert!(!f.vault.is_unlocked());
        assert_eq!(f.vault.changes().len(), 2);
        f.vault.lock();
        f.vault.unlock(&secret("newer-pw")).unwrap();
        assert_eq!(f.vault.changes().len(), 2);
        f.vault.accept_changes().unwrap();
        // Changed while open: sealed with the new key.
        f.vault
            .change_password(&secret("newer-pw"), &secret(PASSWORD))
            .unwrap();
        assert!(f.vault.is_unlocked() && f.sealed());
        assert_eq!(f.reopened(), []);
    }

    #[test]
    fn a_vault_without_a_password_has_no_seal() {
        let mut f = fixture();
        f.vault.remove_password(&secret(PASSWORD)).unwrap();
        assert!(!exists(&f.other).unwrap() && !f.sealed());
        f.vault.lock();
        f.other.execute_batch(MOVE).unwrap();
        assert!(f.vault.unlock_passwordless().unwrap());
        assert!(f.vault.is_unlocked() && !exists(&f.other).unwrap());
        f.vault.trust_host("a", 22, "SHA256:a").unwrap();
        f.vault
            .set_password_from_passwordless(&secret(PASSWORD))
            .unwrap();
        assert!(f.sealed());
        assert_eq!(f.reopened(), []);
    }

    #[test]
    fn a_reset_vault_starts_without_changes() {
        let mut f = fixture();
        assert_eq!(f.tampered(MOVE).len(), 1);
        f.vault.reset(&f.dir.join("old.bak")).unwrap();
        assert!(f.vault.changes().is_empty() && !f.vault.is_unlocked());
        f.vault
            .initialize_with_params(&secret(PASSWORD), kdf(5))
            .unwrap();
        assert_eq!(f.reopened(), []);
    }

    #[test]
    fn a_version_that_knows_fewer_settings_may_save_a_host() {
        let mut f = fixture();
        let without = |field: &str| {
            format!(
                "UPDATE nodes SET data = json_remove(data, '$.settings.{field}', '$.port'); \
                 UPDATE tree_defaults SET data = json_remove(data, '$.{field}')"
            )
        };
        assert_eq!(f.tampered(&without("rdp_no_clipboard")), []);
        // One that is set counts.
        let mut tree = f.vault.load_tree().unwrap();
        let settings = tree.get_mut(f.host).unwrap().settings_mut();
        settings.rdp_no_clipboard = Inheritable::Value(true);
        f.vault.save_tree(&tree).unwrap();
        assert_eq!(f.tampered(&without("rdp_no_clipboard")).len(), 1);
    }

    #[test]
    fn a_large_vault_is_checked_quickly() {
        let mut f = fixture();
        let mut tree = ConnectionTree::new();
        for i in 0..5000 {
            let data = host(format!("10.0.{}.{}", i / 250, i % 250));
            tree.add_connection(None, format!("host {i}"), data)
                .unwrap();
        }
        let start = std::time::Instant::now();
        f.vault.save_tree(&tree).unwrap();
        let saved = start.elapsed();
        let key = f.vault.master_key().unwrap().clone();
        let start = std::time::Instant::now();
        assert_eq!(changes(&f.other, &key, true).unwrap(), []);
        println!("saved in {saved:?}, checked in {:?}", start.elapsed());
    }
}
