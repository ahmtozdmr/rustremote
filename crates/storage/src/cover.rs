//! Encryption of what a stolen vault file must not tell: names, addresses, users
//! and settings of hosts and folders, trusted server keys, domain logins, tags.
//!
//! The values stay in their places, encrypted one by one and bound to that place,
//! so a value moved to another host cannot be read. What the lock screen needs
//! (language, theme) stays plain, and so do ids, the number of entries and which
//! folder they are in.
//!
//! `PRAGMA user_version` says whether it is so: older versions of the app refuse
//! the file instead of finding no hosts in it. A vault without a master password
//! is left plain, everybody has its key.

use std::fmt;

use base64::{engine::general_purpose::STANDARD_NO_PAD, Engine as _};
use rusqlite::types::{FromSql, FromSqlResult, Value, ValueRef};
use rusqlite::{params, Connection, OptionalExtension};
use rustremote_core::{Connection as Host, Settings};
use rustremote_crypto::{blind_index, decrypt, encrypt, MasterKey};

use crate::error::{Result, StorageError};
use crate::migrations::{COVERED_VERSION, SCHEMA_VERSION};
use crate::stored;
use crate::vault::{
    FolderData, BOOKMARKS_KV, DOMAIN_CREDENTIALS_KV, NODE_TAGS_KV, SMART_FOLDERS_KV, WORKSPACES_KV,
};

/// `app_kv` values that name hosts, people or addresses.
pub(crate) const PRIVATE_KV: [&str; 6] = [
    BOOKMARKS_KV,
    DOMAIN_CREDENTIALS_KV,
    NODE_TAGS_KV,
    SMART_FOLDERS_KV,
    WORKSPACES_KV,
    crate::vault::MACHINE_LINKS_KV,
];

/// A value as it is in the file. Reading it never fails: text that is not UTF-8,
/// which SQLite does not mind, counts as nothing. One damaged value must not keep
/// anybody from their vault.
pub(crate) struct Stored(Value);

impl FromSql for Stored {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        Ok(Self(Value::try_from(value).unwrap_or(Value::Null)))
    }
}

/// Name of something that could not be read any more.
const UNREADABLE_NAME: &str = "?";

/// How the values of a vault are written and read.
#[derive(Clone, Copy)]
pub(crate) struct Cover<'a> {
    on: bool,
    key: Option<&'a MasterKey>,
}

impl fmt::Debug for Cover<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Cover").field("on", &self.on).finish()
    }
}

/// A trusted server key.
pub(crate) struct KnownHost {
    pub(crate) host: String,
    pub(crate) port: i64,
    pub(crate) fingerprint: String,
}

impl<'a> Cover<'a> {
    pub(crate) fn new(on: bool, key: Option<&'a MasterKey>) -> Self {
        Self { on, key }
    }

    /// As the vault behind `conn` is written now.
    pub(crate) fn of(conn: &Connection, key: Option<&'a MasterKey>) -> Result<Self> {
        Ok(Self::new(is_on(conn)?, key))
    }

    fn key(self) -> Result<&'a MasterKey> {
        self.key.ok_or(StorageError::Locked)
    }

    /// What to store for `text`. `place` must be given again to read it.
    pub(crate) fn put(self, place: &str, text: &str) -> Result<Value> {
        Ok(if self.on {
            Value::Blob(encrypt(self.key()?, text.as_bytes(), &aad(place))?)
        } else {
            Value::Text(text.to_owned())
        })
    }

    /// Read what [`Cover::put`] made. Plain text among encrypted values was not
    /// written by this app.
    pub(crate) fn get(self, place: &str, stored: &Stored) -> Result<String> {
        let broken = || StorageError::InvalidData(format!("{place} cannot be read"));
        match &stored.0 {
            Value::Text(text) if !self.on => Ok(text.clone()),
            Value::Blob(blob) => {
                let text = decrypt(self.key()?, blob, &aad(place))?;
                String::from_utf8(text.to_vec()).map_err(|_| broken())
            }
            _ => Err(broken()),
        }
    }

    /// Where the key of `host:port` is stored: `host` and `port` of its row. The
    /// address itself is only inside.
    pub(crate) fn known_host_row(self, host: &str, port: i64) -> Result<(String, i64)> {
        if !self.on {
            return Ok((host.to_owned(), port));
        }
        let index = blind_index(self.key()?, format!("known-host:{host}:{port}/").as_bytes());
        Ok((STANDARD_NO_PAD.encode(index), 0))
    }

    /// What to store in the `fingerprint` of the row.
    pub(crate) fn put_known_host(self, known: &KnownHost) -> Result<(String, i64, Value)> {
        let (host, port) = self.known_host_row(&known.host, known.port)?;
        let value = if self.on {
            let text = serde_json::to_string(&(&known.host, known.port, &known.fingerprint))?;
            self.put(&known_host_place(&host), &text)?
        } else {
            Value::Text(known.fingerprint.clone())
        };
        Ok((host, port, value))
    }

    pub(crate) fn get_known_host(
        self,
        host: String,
        port: i64,
        stored: &Stored,
    ) -> Result<KnownHost> {
        let text = self.get(&known_host_place(&host), stored)?;
        if !matches!(stored.0, Value::Blob(_)) {
            return Ok(KnownHost {
                host,
                port,
                fingerprint: text,
            });
        }
        let (host, port, fingerprint) = serde_json::from_str(&text)?;
        Ok(KnownHost {
            host,
            port,
            fingerprint,
        })
    }

    /// A value of [`PRIVATE_KV`]. One that cannot be read counts as missing: tags
    /// must not keep somebody from their hosts, and the seal reports the rest.
    pub(crate) fn private_value(self, conn: &Connection, name: &str) -> Result<Option<String>> {
        let stored: Option<Stored> = conn
            .query_row(
                "SELECT value FROM app_kv WHERE key = ?1",
                params![name],
                |row| row.get(0),
            )
            .optional()?;
        let Some(stored) = stored else {
            return Ok(None);
        };
        match self.get(&value_place(name), &stored) {
            Ok(text) => Ok(Some(text)),
            Err(StorageError::Locked) => Err(StorageError::Locked),
            Err(err) => {
                tracing::warn!("vault: {name}: {err}");
                Ok(None)
            }
        }
    }

    pub(crate) fn set_private_value(self, conn: &Connection, name: &str, text: &str) -> Result<()> {
        conn.execute(
            "INSERT INTO app_kv (key, value) VALUES (?1, ?2) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![name, self.put(&value_place(name), text)?],
        )?;
        Ok(())
    }
}

fn aad(place: &str) -> Vec<u8> {
    format!("rustremote:cover:{place}").into_bytes()
}

pub(crate) fn name_place(id: &str) -> String {
    format!("node:{id}:name")
}

pub(crate) fn data_place(id: &str) -> String {
    format!("node:{id}:data")
}

pub(crate) fn icon_place(id: &str) -> String {
    format!("node:{id}:icon")
}

/// Place of the settings every host starts from.
pub(crate) const DEFAULTS_PLACE: &str = "defaults";

fn known_host_place(row: &str) -> String {
    format!("known-host:{row}")
}

fn value_place(name: &str) -> String {
    format!("value:{name}")
}

/// Whether the vault is written encrypted. Works while locked.
pub(crate) fn is_on(conn: &Connection) -> Result<bool> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    Ok(version >= COVERED_VERSION)
}

/// Whether there are encrypted hosts although the vault says it is plain.
pub(crate) fn is_mixed(conn: &Connection) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM nodes WHERE typeof(data) = 'blob')";
    Ok(!is_on(conn)? && conn.query_row(sql, [], |row| row.get(0))?)
}

pub(crate) fn mark(conn: &Connection, on: bool) -> Result<()> {
    let version = if on { COVERED_VERSION } else { SCHEMA_VERSION };
    Ok(conn.pragma_update(None, "user_version", version)?)
}

/// Write everything again, from `old` to `new`, and mark the vault accordingly.
/// What cannot be read is replaced by something empty, so the vault can be opened
/// at all; the seal has reported it before. Call it in a transaction.
pub(crate) fn rewrite(conn: &Connection, old: Cover<'_>, new: Cover<'_>) -> Result<()> {
    old.key.map_or(Err(StorageError::Locked), |_| Ok(()))?;
    let tolerate = |read: Result<String>, instead: &dyn Fn() -> Result<String>| match read {
        Ok(text) => Ok(text),
        Err(StorageError::Locked) => Err(StorageError::Locked),
        Err(err) => {
            tracing::warn!("vault: {err}");
            instead()
        }
    };

    if let Some(stored) = conn
        .query_row("SELECT data FROM tree_defaults WHERE id = 1", [], |row| {
            row.get::<_, Stored>(0)
        })
        .optional()?
    {
        let text = tolerate(old.get(DEFAULTS_PLACE, &stored), &|| {
            Ok(stored::to_string(&Settings::default())?)
        })?;
        conn.execute(
            "UPDATE tree_defaults SET data = ?1 WHERE id = 1",
            params![new.put(DEFAULTS_PLACE, &text)?],
        )?;
    }

    let nodes: Vec<(String, String, Stored, Stored, Stored)> = conn
        .prepare("SELECT id, kind, name, data, icon FROM nodes")?
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })?
        .collect::<std::result::Result<_, _>>()?;
    let mut update =
        conn.prepare("UPDATE nodes SET name = ?2, data = ?3, icon = ?4 WHERE id = ?1")?;
    for (id, kind, name, data, icon) in nodes {
        let (at_name, at_data, at_icon) = (name_place(&id), data_place(&id), icon_place(&id));
        let name = tolerate(old.get(&at_name, &name), &|| Ok(UNREADABLE_NAME.to_owned()))?;
        let data = tolerate(old.get(&at_data, &data), &|| {
            Ok(if kind == "folder" {
                stored::to_string(&FolderData::default())?
            } else {
                stored::to_string(&Host::default())?
            })
        })?;
        // Only a picture.
        let icon = match old.get(&at_icon, &icon) {
            Ok(icon) => new.put(&at_icon, &icon)?,
            Err(_) => Value::Null,
        };
        update.execute(params![
            id,
            new.put(&at_name, &name)?,
            new.put(&at_data, &data)?,
            icon
        ])?;
    }

    let known: Vec<(String, i64, Stored, i64)> = conn
        .prepare("SELECT host, port, fingerprint, added_at FROM known_hosts")?
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<std::result::Result<_, _>>()?;
    conn.execute("DELETE FROM known_hosts", [])?;
    let mut insert = conn.prepare(
        "INSERT OR REPLACE INTO known_hosts (host, port, fingerprint, added_at) \
         VALUES (?1, ?2, ?3, ?4)",
    )?;
    for (host, port, stored, added_at) in known {
        // Without it the server is asked about again.
        let Ok(entry) = old.get_known_host(host, port, &stored) else {
            continue;
        };
        let (host, port, value) = new.put_known_host(&entry)?;
        insert.execute(params![host, port, value, added_at])?;
    }

    for name in PRIVATE_KV {
        match old.private_value(conn, name)? {
            Some(text) => new.set_private_value(conn, name, &text)?,
            None => {
                conn.execute("DELETE FROM app_kv WHERE key = ?1", params![name])?;
            }
        }
    }
    mark(conn, new.on)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use rustremote_core::{ConnectionTree, DomainCredential, NodeId, SmartFolder};
    use rustremote_crypto::{KdfParams, SecretString};
    use uuid::Uuid;

    use super::*;
    use crate::seal::ChangeKind;
    use crate::Vault;

    const PASSWORD: &str = "master-pw";
    /// Everything here is unique enough to be searched for in the file.
    const PRIVATE: [&str; 9] = [
        "Folderlabel",
        "Hostlabel",
        "10.77.66.55",
        "Userlabel",
        "Taglabel",
        "Domainlabel",
        "Smartlabel",
        "Machinelabel",
        "SHA256:Keylabel",
    ];

    fn secret(text: &str) -> SecretString {
        SecretString::new(text)
    }

    fn kdf(salt: u8) -> KdfParams {
        KdfParams::with_costs(1024, 1, 1, [salt; 16])
    }

    struct Files(PathBuf);

    impl Files {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("rr-cover-{}", Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn open(&self) -> Vault {
            Vault::open(self.0.join("vault.db")).unwrap()
        }

        /// What of [`PRIVATE`] is in the vault and the files beside it.
        fn readable(&self) -> Vec<&'static str> {
            let bytes: Vec<u8> = std::fs::read_dir(&self.0)
                .unwrap()
                .flat_map(|file| std::fs::read(file.unwrap().path()).unwrap())
                .collect();
            let found = |text: &&str| {
                let text = text.as_bytes();
                bytes.windows(text.len()).any(|part| part == text)
            };
            PRIVATE.into_iter().filter(found).collect()
        }
    }

    impl Drop for Files {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn fill(vault: &mut Vault) -> (ConnectionTree, NodeId, NodeId) {
        let mut tree = ConnectionTree::new();
        let folder = tree.add_folder(None, "Folderlabel").unwrap();
        let mut host = Host {
            host: "10.77.66.55".into(),
            ..Host::default()
        };
        host.settings.username = rustremote_core::Inheritable::Value(Some("Userlabel".to_owned()));
        let id = tree
            .add_connection(Some(folder), "Hostlabel", host)
            .unwrap();
        tree.set_tags(id, ["Taglabel"]).unwrap();
        vault.save_tree(&tree).unwrap();
        vault
            .trust_host("10.77.66.55", 22, "SHA256:Keylabel")
            .unwrap();
        let login = DomainCredential {
            id: Uuid::new_v4(),
            names: vec!["Domainlabel".into()],
            username: "Userlabel".into(),
        };
        vault.save_domain_credential(login, None).unwrap();
        let smart = SmartFolder {
            id: Uuid::new_v4(),
            name: "Smartlabel".into(),
            query: "ssh".into(),
        };
        vault.set_smart_folders(vec![smart]).unwrap();
        vault
            .set_private_value(crate::vault::MACHINE_LINKS_KV, "Machinelabel")
            .unwrap();
        (tree, folder, id)
    }

    fn check(vault: &Vault, tree: &ConnectionTree) {
        assert_eq!(&vault.load_tree().unwrap(), tree);
        let key = vault.known_host("10.77.66.55", 22).unwrap();
        assert_eq!(key.as_deref(), Some("SHA256:Keylabel"));
        assert_eq!(vault.known_host("10.77.66.55", 2222).unwrap(), None);
        let logins = vault.domain_credentials().unwrap();
        assert_eq!(logins[0].names, ["Domainlabel"]);
        assert_eq!(vault.smart_folders().unwrap()[0].name, "Smartlabel");
        let links = vault.private_value(crate::vault::MACHINE_LINKS_KV).unwrap();
        assert_eq!(links.as_deref(), Some("Machinelabel"));
    }

    /// A vault as 0.3.5 leaves it.
    fn old_vault(files: &Files) -> (Vault, ConnectionTree) {
        let mut vault = files.open();
        vault
            .initialize_with_params(&secret(PASSWORD), kdf(1))
            .unwrap();
        vault
            .write_covered(vault.master_key().unwrap(), false)
            .unwrap();
        let (tree, ..) = fill(&mut vault);
        (vault, tree)
    }

    fn reopen(files: &Files, vault: Vault, password: &str) -> Vault {
        drop(vault);
        let mut vault = files.open();
        vault.unlock(&secret(password)).unwrap();
        vault
    }

    #[test]
    fn a_new_vault_tells_nothing_about_its_hosts() {
        let files = Files::new();
        let mut vault = files.open();
        vault
            .initialize_with_params(&secret(PASSWORD), kdf(1))
            .unwrap();
        assert!(vault.hosts_encrypted().unwrap());
        let (tree, folder, _) = fill(&mut vault);
        vault.set_expanded(&[folder], true).unwrap();
        assert_eq!(files.readable(), [""; 0]);
        let mut vault = reopen(&files, vault, PASSWORD);
        assert!(vault.is_unlocked());
        assert_eq!(files.readable(), [""; 0]);
        vault.set_expanded(&[folder], false).unwrap();
        vault.save_tree(&tree).unwrap();
        check(&vault, &tree);
    }

    #[test]
    fn an_old_vault_stays_as_it_is_until_somebody_agrees() {
        let files = Files::new();
        let (vault, tree) = old_vault(&files);
        assert_eq!(files.readable(), PRIVATE);
        let mut vault = reopen(&files, vault, PASSWORD);
        assert!(vault.is_unlocked() && !vault.hosts_encrypted().unwrap());
        vault
            .change_password(&secret(PASSWORD), &secret("newer-pw"))
            .unwrap();
        assert!(!vault.hosts_encrypted().unwrap());
        check(&vault, &tree);
        vault.lock();
        assert!(matches!(vault.encrypt_hosts(), Err(StorageError::Locked)));
        vault.unlock(&secret("newer-pw")).unwrap();

        vault.encrypt_hosts().unwrap();
        assert!(vault.hosts_encrypted().unwrap());
        // Nothing is left in free pages or in the write-ahead log either.
        assert_eq!(files.readable(), [""; 0]);
        check(&vault, &tree);
        vault.encrypt_hosts().unwrap();
        let mut vault = reopen(&files, vault, "newer-pw");
        assert!(vault.is_unlocked());
        check(&vault, &tree);
        vault
            .change_password(&secret("newer-pw"), &secret(PASSWORD))
            .unwrap();
        check(&reopen(&files, vault, PASSWORD), &tree);
        assert_eq!(files.readable(), [""; 0]);
    }

    #[test]
    fn a_failed_conversion_changes_nothing() {
        let files = Files::new();
        let (mut vault, tree) = old_vault(&files);
        // Fails after the hosts have been written.
        vault
            .conn
            .execute_batch(
                "CREATE TRIGGER stop BEFORE UPDATE ON app_kv \
                 BEGIN SELECT RAISE(ABORT, 'no space'); END;",
            )
            .unwrap();
        assert!(vault.encrypt_hosts().is_err());
        assert!(!vault.hosts_encrypted().unwrap());
        vault.conn.execute_batch("DROP TRIGGER stop").unwrap();
        check(&vault, &tree);
        let mut vault = reopen(&files, vault, PASSWORD);
        assert!(vault.is_unlocked());
        vault.encrypt_hosts().unwrap();
        check(&vault, &tree);
    }

    #[test]
    fn a_vault_without_a_password_is_plain() {
        let files = Files::new();
        let mut vault = files.open();
        vault.initialize_passwordless().unwrap();
        let (tree, ..) = fill(&mut vault);
        assert!(!vault.hosts_encrypted().unwrap());
        assert!(matches!(
            vault.encrypt_hosts(),
            Err(StorageError::MasterPasswordRequired)
        ));
        vault
            .set_password_from_passwordless(&secret(PASSWORD))
            .unwrap();
        assert!(vault.hosts_encrypted().unwrap());
        assert_eq!(files.readable(), [""; 0]);
        check(&vault, &tree);
        vault.remove_password(&secret(PASSWORD)).unwrap();
        assert!(!vault.hosts_encrypted().unwrap());
        check(&vault, &tree);
        // One that starts anew is encrypted again.
        vault.reset(&files.0.join("old.bak")).unwrap();
        assert!(!vault.hosts_encrypted().unwrap());
        vault
            .initialize_with_params(&secret(PASSWORD), kdf(2))
            .unwrap();
        assert!(vault.hosts_encrypted().unwrap());
    }

    /// A vault, a host that somebody without the password may write to, and what
    /// must be left after accepting it.
    #[test]
    fn values_of_somebody_else_are_reported_and_do_not_lock_anybody_out() {
        let host = "kind = 'connection'";
        let cases = [
            format!("UPDATE nodes SET name = 'evil' WHERE {host}"),
            format!("UPDATE nodes SET name = CAST(x'ff00' AS TEXT) WHERE {host}"),
            format!("UPDATE nodes SET name = x'0102' WHERE {host}"),
            format!("UPDATE nodes SET data = 5 WHERE {host}"),
            // Written by us, for another place.
            format!("UPDATE nodes SET name = (SELECT name FROM nodes WHERE kind = 'folder') WHERE {host}"),
        ];
        for sql in cases {
            let files = Files::new();
            let mut vault = files.open();
            vault
                .initialize_with_params(&secret(PASSWORD), kdf(1))
                .unwrap();
            let (_, folder, id) = fill(&mut vault);
            let code = vault.create_recovery_key_with_params(kdf(3)).unwrap();
            vault.lock();
            vault.conn.execute_batch(&sql).unwrap();
            vault.unlock(&secret(PASSWORD)).unwrap();
            assert!(!vault.is_unlocked(), "{sql}");
            let kinds: Vec<_> = vault.changes().iter().map(|change| change.kind).collect();
            assert_eq!(kinds, [ChangeKind::Host], "{sql}");
            // The recovery key is not in the way of it either.
            vault.lock();
            vault
                .recover_with_key_params(&code, &secret("newer-pw"), kdf(4))
                .unwrap();
            assert_eq!(vault.changes().len(), 1, "{sql}");
            vault.accept_changes().unwrap();
            let tree = vault.load_tree().unwrap();
            assert_eq!(tree.get(folder).unwrap().name, "Folderlabel");
            assert!(tree.get(id).is_some(), "{sql}");
            assert!(vault.hosts_encrypted().unwrap());
            let vault = reopen(&files, vault, "newer-pw");
            assert!(vault.is_unlocked(), "{sql}");
        }
    }

    #[test]
    fn taking_off_the_mark_does_not_make_new_hosts_plain() {
        let files = Files::new();
        let mut vault = files.open();
        vault
            .initialize_with_params(&secret(PASSWORD), kdf(1))
            .unwrap();
        let (tree, ..) = fill(&mut vault);
        vault.lock();
        mark(&vault.conn, false).unwrap();
        vault.unlock(&secret(PASSWORD)).unwrap();
        assert!(vault.is_unlocked() && vault.hosts_encrypted().unwrap());
        check(&vault, &tree);
    }

    #[test]
    fn versions_up_to_0_3_5_refuse_an_encrypted_vault() {
        let mut vault = Vault::open_in_memory().unwrap();
        vault
            .initialize_with_params(&secret(PASSWORD), kdf(1))
            .unwrap();
        let version: i64 = vault
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        // They accept up to 5.
        assert_eq!((SCHEMA_VERSION, version), (5, 6));
    }

    /// `cargo test --release -p rustremote-storage -- --ignored --nocapture speed`
    #[test]
    #[ignore = "measures"]
    fn speed_with_5000_hosts() {
        let files = Files::new();
        let (mut vault, _) = old_vault(&files);
        let mut tree = ConnectionTree::new();
        for folder in 0..100 {
            let parent = tree.add_folder(None, format!("folder {folder}")).unwrap();
            for host in 0..50 {
                let data = Host {
                    host: format!("10.0.{folder}.{host}"),
                    ..Host::default()
                };
                let name = format!("host {folder}-{host}");
                tree.add_connection(Some(parent), name, data).unwrap();
            }
        }
        let measure = |vault: &mut Vault, what: &str| {
            let start = std::time::Instant::now();
            vault.save_tree(&tree).unwrap();
            let saved = start.elapsed();
            vault.lock();
            let start = std::time::Instant::now();
            vault.unlock(&secret(PASSWORD)).unwrap();
            let unlocked = start.elapsed();
            let start = std::time::Instant::now();
            vault.load_tree().unwrap();
            println!(
                "{what}: save {saved:?}, unlock {unlocked:?}, load {:?}",
                start.elapsed()
            );
        };
        measure(&mut vault, "plain");
        let start = std::time::Instant::now();
        vault.encrypt_hosts().unwrap();
        println!("conversion {:?}", start.elapsed());
        measure(&mut vault, "encrypted");
        measure(&mut vault, "encrypted");
    }
}
