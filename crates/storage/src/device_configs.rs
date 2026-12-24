//! Configurations of switches and firewalls: compressed, encrypted, and only
//! stored again when something changed.
//!
//! They have a key of their own, which is a credential of the vault. So a
//! version of the app that knows nothing about them can change the master
//! password and leaves them readable.

use std::collections::HashSet;
use std::io::{Read, Write};

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use rusqlite::{params, Connection, OptionalExtension};
use rustremote_core::device_config::{diff_configs, same_config, ConfigKind, ConfigState};
use rustremote_core::{ConnectionTree, NodeId};
use rustremote_crypto::cipher::{decrypt_secret, encrypt_secret};
use rustremote_crypto::{decrypt, encrypt, MasterKey, SecretString};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::backup::BackupDeviceConfig;
use crate::error::{Result, StorageError};
use crate::vault::{credential_aad, unix_timestamp_secs, Vault};

/// Configurations kept per device. Only changes are stored, so this is ten
/// changes and not ten days.
pub const KEEP_PER_DEVICE: usize = 10;
/// Longest configuration that is read back; a guard against a damaged row.
const MAX_TEXT: u64 = 64 * 1024 * 1024;

/// Credential holding the key of the configurations.
const KEY_REF: &str = "device-config-key";

/// What is known about a stored configuration. Encrypted like the text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigMeta {
    /// Kind of the device.
    pub kind: ConfigKind,
    /// Name of the connection then; the device may be gone from the tree.
    pub name: String,
    /// Address it was read from.
    pub host: String,
    /// The line a configuration ends with was there.
    pub complete: bool,
    /// What the device says about its last change.
    #[serde(default)]
    pub note: Option<String>,
    /// Number of lines.
    pub lines: usize,
    /// Length of the text in bytes.
    pub bytes: usize,
    /// Lines added since the configuration before it, `None` for the first one.
    #[serde(default)]
    pub added: Option<usize>,
    /// Lines removed since the configuration before it.
    #[serde(default)]
    pub removed: Option<usize>,
    /// When it was last seen unchanged, in Unix seconds.
    pub checked_at: i64,
}

/// A stored configuration without its text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigVersion {
    /// Its id.
    pub id: Uuid,
    /// The connection it was read with.
    pub node_id: NodeId,
    /// When it was read first, in Unix seconds.
    pub taken_at: i64,
    /// Space it takes in the vault, in bytes.
    pub stored: usize,
    /// What is known about it.
    #[serde(flatten)]
    pub meta: ConfigMeta,
}

/// A configuration as it was read.
pub struct NewConfig<'a> {
    /// The connection it was read with.
    pub node: NodeId,
    /// Name of the connection.
    pub name: &'a str,
    /// Address it was read from.
    pub host: &'a str,
    /// Kind of the device.
    pub kind: ConfigKind,
    /// The configuration itself.
    pub text: &'a str,
}

/// What came of storing a configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoredConfig {
    /// The first one of this device.
    First(Uuid),
    /// Nothing changed since this one.
    Same(Uuid),
    /// Stored, because something changed.
    Changed {
        /// The new one.
        id: Uuid,
        /// The one it was compared with.
        before: Uuid,
        /// Lines added.
        added: usize,
        /// Lines removed.
        removed: usize,
    },
}

fn meta_aad(id: &str) -> Vec<u8> {
    format!("rustremote:device-config:{id}:meta").into_bytes()
}

fn data_aad(id: &str) -> Vec<u8> {
    format!("rustremote:device-config:{id}:data").into_bytes()
}

fn broken(what: impl std::fmt::Display) -> StorageError {
    StorageError::InvalidData(format!("device configuration: {what}"))
}

pub(crate) fn pack(text: &str) -> Result<Zeroizing<Vec<u8>>> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(text.as_bytes()).map_err(broken)?;
    Ok(Zeroizing::new(encoder.finish().map_err(broken)?))
}

pub(crate) fn unpack(data: &[u8]) -> Result<Zeroizing<String>> {
    let mut text = Zeroizing::new(String::new());
    let read = ZlibDecoder::new(data)
        .take(MAX_TEXT + 1)
        .read_to_string(&mut text)
        .map_err(broken)?;
    if read as u64 > MAX_TEXT {
        return Err(broken("too long"));
    }
    Ok(text)
}

/// The key stored as the credential `name`.
pub(crate) fn data_key(
    conn: &Connection,
    master: &MasterKey,
    name: &str,
) -> Result<Option<MasterKey>> {
    let blob: Option<Vec<u8>> = conn
        .query_row(
            "SELECT secret FROM credentials WHERE id = ?1",
            params![name],
            |row| row.get(0),
        )
        .optional()?;
    let Some(blob) = blob else { return Ok(None) };
    let text = decrypt_secret(master, &blob, &credential_aad(name))?;
    let bytes = Zeroizing::new(BASE64.decode(text.expose()).map_err(broken)?);
    Ok(Some(MasterKey::from_slice(&bytes)?))
}

/// Make a key and store it as the credential `name`.
pub(crate) fn new_data_key(conn: &Connection, master: &MasterKey, name: &str) -> Result<MasterKey> {
    let key = MasterKey::generate();
    let text = SecretString::new(BASE64.encode(key.as_bytes()));
    let blob = encrypt_secret(master, &text, &credential_aad(name))?;
    conn.execute(
        "INSERT INTO credentials (id, secret, updated_at) VALUES (?1, ?2, ?3) \
         ON CONFLICT(id) DO UPDATE SET secret = excluded.secret, updated_at = excluded.updated_at",
        params![name, blob, unix_timestamp_secs()],
    )?;
    Ok(key)
}

/// Give the configurations a new key, as part of a new master password: who
/// knew the old one must not be able to read later configurations. The key
/// credential itself is encrypted with `master` already.
pub(crate) fn change_key(conn: &Connection, master: &MasterKey) -> Result<()> {
    let Some(old) = data_key(conn, master, KEY_REF)? else {
        return Ok(());
    };
    let new = new_data_key(conn, master, KEY_REF)?;
    let ids: Vec<String> = conn
        .prepare("SELECT id FROM device_configs")?
        .query_map([], |row| row.get(0))?
        .collect::<std::result::Result<_, _>>()?;
    // One at a time: together they can be large.
    for id in ids {
        let (meta, data): (Vec<u8>, Vec<u8>) = conn.query_row(
            "SELECT meta, data FROM device_configs WHERE id = ?1",
            params![id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let again = |blob: &[u8], aad: &[u8]| encrypt(&new, &decrypt(&old, blob, aad)?, aad);
        conn.execute(
            "UPDATE device_configs SET meta = ?1, data = ?2 WHERE id = ?3",
            params![
                again(&meta, &meta_aad(&id))?,
                again(&data, &data_aad(&id))?,
                id
            ],
        )?;
    }
    Ok(())
}

impl Vault {
    fn config_key(&self) -> Result<Option<MasterKey>> {
        data_key(&self.conn, self.key()?, KEY_REF)
    }

    /// Whether there are device configurations (works while locked).
    pub fn has_device_configs(&self) -> Result<bool> {
        Ok(self
            .conn
            .query_row("SELECT EXISTS (SELECT 1 FROM device_configs)", [], |row| {
                row.get(0)
            })?)
    }

    /// The stored configurations, the newest first.
    pub fn device_configs(&self) -> Result<Vec<ConfigVersion>> {
        self.configs_where("?1 IS NULL", None)
    }

    fn configs_of(&self, node: NodeId) -> Result<Vec<ConfigVersion>> {
        self.configs_where("node_id = ?1", Some(node.0.to_string()))
    }

    fn configs_where(&self, rule: &str, value: Option<String>) -> Result<Vec<ConfigVersion>> {
        // Without the key they are from a vault that was reset by an older version.
        let Some(key) = self.config_key()? else {
            return Ok(Vec::new());
        };
        let mut stmt = self.conn.prepare(&format!(
            "SELECT id, node_id, taken_at, meta, length(data) FROM device_configs \
             WHERE {rule} ORDER BY taken_at DESC, rowid DESC"
        ))?;
        let rows = stmt.query_map(params![value], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, Vec<u8>>(3)?,
                row.get::<_, i64>(4)?,
            ))
        })?;
        let mut versions = Vec::new();
        for row in rows {
            let (id, node, taken_at, meta, stored) = row?;
            let meta = decrypt(&key, &meta, &meta_aad(&id))?;
            versions.push(ConfigVersion {
                id: Uuid::parse_str(&id).map_err(broken)?,
                node_id: NodeId(Uuid::parse_str(&node).map_err(broken)?),
                taken_at,
                stored: usize::try_from(stored).unwrap_or_default(),
                meta: serde_json::from_slice(&meta)?,
            });
        }
        Ok(versions)
    }

    fn packed_config(&self, id: Uuid) -> Result<Option<Zeroizing<Vec<u8>>>> {
        let Some(key) = self.config_key()? else {
            return Ok(None);
        };
        let id = id.to_string();
        let blob: Option<Vec<u8>> = self
            .conn
            .query_row(
                "SELECT data FROM device_configs WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        blob.map(|blob| Ok(decrypt(&key, &blob, &data_aad(&id))?))
            .transpose()
    }

    /// Text of a stored configuration.
    pub fn device_config_text(&self, id: Uuid) -> Result<Option<Zeroizing<String>>> {
        self.packed_config(id)?
            .map(|data| unpack(&data))
            .transpose()
    }

    fn put_config(
        &self,
        key: &MasterKey,
        node: NodeId,
        taken_at: i64,
        meta: &ConfigMeta,
        packed: &[u8],
    ) -> Result<Uuid> {
        let id = Uuid::new_v4();
        let text = id.to_string();
        self.conn.execute(
            "INSERT INTO device_configs (id, node_id, taken_at, meta, data) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                text,
                node.0.to_string(),
                taken_at,
                encrypt(key, &serde_json::to_vec(meta)?, &meta_aad(&text))?,
                encrypt(key, packed, &data_aad(&text))?,
            ],
        )?;
        Ok(id)
    }

    /// The key for new configurations; made with the first one. Refused in a
    /// vault without a master password: a configuration holds password hashes.
    fn config_key_for_writing(&self) -> Result<MasterKey> {
        if self.is_passwordless()? {
            return Err(StorageError::MasterPasswordRequired);
        }
        if let Some(key) = self.config_key()? {
            return Ok(key);
        }
        // Whatever is there without a key can never be read again.
        self.conn.execute("DELETE FROM device_configs", [])?;
        new_data_key(&self.conn, self.key()?, KEY_REF)
    }

    /// Store a configuration that was read `now`, unless nothing changed since
    /// the last one. Older ones beyond [`KEEP_PER_DEVICE`] are deleted.
    pub fn store_device_config(&mut self, new: &NewConfig<'_>, now: i64) -> Result<StoredConfig> {
        let complete = match new.kind.check(new.text) {
            ConfigState::Complete => true,
            ConfigState::NoEnd => false,
            ConfigState::NotConfig => return Err(broken("not a configuration")),
        };
        // Undone when dropped before the commit.
        let tx = self.conn.unchecked_transaction()?;
        let key = self.config_key_for_writing()?;
        let mine = self.configs_of(new.node)?;
        // Against half a configuration everything after the cut looks new.
        let before = mine
            .iter()
            .find(|version| version.meta.complete)
            .filter(|_| complete)
            .or(mine.first())
            .cloned();
        let mut change = None;
        if let Some(before) = &before {
            let old = self
                .device_config_text(before.id)?
                .ok_or_else(|| broken("no text"))?;
            // Read as another kind it is another configuration.
            let same_kind = before.meta.kind == new.kind && before.meta.complete == complete;
            if same_kind && same_config(new.kind, &old, new.text) {
                let meta = ConfigMeta {
                    checked_at: now.max(before.meta.checked_at),
                    name: new.name.to_owned(),
                    host: new.host.to_owned(),
                    ..before.meta.clone()
                };
                let id = before.id.to_string();
                tx.execute(
                    "UPDATE device_configs SET meta = ?1 WHERE id = ?2",
                    params![
                        encrypt(&key, &serde_json::to_vec(&meta)?, &meta_aad(&id))?,
                        id
                    ],
                )?;
                tx.commit()?;
                return Ok(StoredConfig::Same(before.id));
            }
            let diff = diff_configs(new.kind, &old, new.text);
            change = Some((before.id, diff.added, diff.removed));
        }
        let meta = ConfigMeta {
            kind: new.kind,
            name: new.name.to_owned(),
            host: new.host.to_owned(),
            complete,
            note: new.kind.change_note(new.text),
            lines: new.text.lines().count(),
            bytes: new.text.len(),
            added: change.map(|(_, added, _)| added),
            removed: change.map(|(_, _, removed)| removed),
            checked_at: now,
        };
        let id = self.put_config(&key, new.node, now, &meta, &pack(new.text)?)?;
        // Half configurations must not push the last whole one out.
        let whole = if complete {
            None
        } else {
            mine.iter().find(|version| version.meta.complete)
        };
        for old in mine.iter().skip(KEEP_PER_DEVICE - 1) {
            if whole.is_none_or(|whole| whole.id != old.id) {
                self.delete_config(old.id)?;
            }
        }
        tx.commit()?;
        Ok(match change {
            Some((before, added, removed)) => StoredConfig::Changed {
                id,
                before,
                added,
                removed,
            },
            None => StoredConfig::First(id),
        })
    }

    fn delete_config(&self, id: Uuid) -> Result<()> {
        self.conn.execute(
            "DELETE FROM device_configs WHERE id = ?1",
            params![id.to_string()],
        )?;
        Ok(())
    }

    /// Delete stored configurations, all or nothing.
    pub fn delete_device_configs(&mut self, ids: &[Uuid]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        for id in ids {
            self.delete_config(*id)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The newest whole configuration of every device in `tree`, which may hold
    /// more than the vault does; half a one only if there is no other.
    pub fn newest_device_configs(&self, tree: &ConnectionTree) -> Result<Vec<ConfigVersion>> {
        let mut versions = self.device_configs()?;
        // Stable: the newest whole one comes first.
        versions.sort_by_key(|version| !version.meta.complete);
        let mut seen = HashSet::new();
        versions
            .retain(|version| tree.get(version.node_id).is_some() && seen.insert(version.node_id));
        Ok(versions)
    }

    /// [`Vault::newest_device_configs`] for a backup. The older ones stay out:
    /// every backup file would carry them again.
    pub(crate) fn latest_device_configs(&self) -> Result<Vec<BackupDeviceConfig>> {
        let mut latest = Vec::new();
        for version in self.newest_device_configs(&self.load_tree()?)? {
            if let Some(data) = self.packed_config(version.id)? {
                latest.push(BackupDeviceConfig {
                    node: version.node_id,
                    taken_at: version.taken_at,
                    meta: version.meta,
                    data: BASE64.encode(&*data),
                });
            }
        }
        Ok(latest)
    }

    /// Add the configurations of a backup. `node` gives the restored connection
    /// for one of the backup. Returns how many were added.
    pub fn restore_device_configs(
        &mut self,
        configs: &[BackupDeviceConfig],
        node: impl Fn(NodeId) -> Option<NodeId>,
    ) -> Result<usize> {
        if configs.is_empty() {
            return Ok(0);
        }
        let tx = self.conn.unchecked_transaction()?;
        let key = self.config_key_for_writing()?;
        let mut added = 0;
        for config in configs {
            let Some(node) = node(config.node) else {
                continue;
            };
            let data = Zeroizing::new(BASE64.decode(&config.data).map_err(broken)?);
            // A row that cannot be read would break every later comparison.
            unpack(&data)?;
            let meta = ConfigMeta {
                added: None,
                removed: None,
                ..config.meta.clone()
            };
            self.put_config(&key, node, config.taken_at, &meta, &data)?;
            added += 1;
        }
        tx.commit()?;
        Ok(added)
    }
}

#[cfg(test)]
mod tests {
    use rustremote_core::{Connection as Host, ConnectionTree};
    use rustremote_crypto::KdfParams;

    use super::*;

    fn params() -> KdfParams {
        KdfParams::with_costs(1024, 1, 1, [7; 16])
    }

    fn password(text: &str) -> SecretString {
        SecretString::new(text)
    }

    fn vault() -> (Vault, NodeId) {
        let mut vault = Vault::open_in_memory().unwrap();
        vault
            .initialize_with_params(&password("master-pw"), params())
            .unwrap();
        let mut tree = ConnectionTree::new();
        let node = tree.add_connection(None, "sw1", Host::default()).unwrap();
        vault.save_tree(&tree).unwrap();
        (vault, node)
    }

    fn config(description: &str) -> String {
        format!("hostname sw1\ninterface Gi1/0/1\n description {description}\nend")
    }

    fn store(vault: &mut Vault, node: NodeId, text: &str, now: i64) -> StoredConfig {
        let new = NewConfig {
            node,
            name: "sw1",
            host: "10.0.0.1",
            kind: ConfigKind::Cisco,
            text,
        };
        vault.store_device_config(&new, now).unwrap()
    }

    #[test]
    fn only_a_change_is_stored_again() {
        let (mut vault, node) = vault();
        assert!(vault.device_configs().unwrap().is_empty());
        let StoredConfig::First(first) = store(&mut vault, node, &config("a"), 100) else {
            panic!()
        };
        let dated = format!(
            "! Last configuration change at 10:00 by ops\n{}",
            config("a")
        );
        assert_eq!(
            store(&mut vault, node, &dated, 200),
            StoredConfig::Same(first)
        );
        let changed = store(&mut vault, node, &config("b"), 300);
        let StoredConfig::Changed {
            id,
            before,
            added: 1,
            removed: 1,
        } = changed
        else {
            panic!("{changed:?}")
        };
        assert_eq!(before, first);
        let list = vault.device_configs().unwrap();
        let times: Vec<_> = list
            .iter()
            .map(|v| (v.taken_at, v.meta.checked_at))
            .collect();
        assert_eq!(times, [(300, 300), (100, 200)]);
        assert_eq!((list[0].id, list[0].meta.added), (id, Some(1)));
        assert_eq!(
            vault.device_config_text(first).unwrap().unwrap().as_str(),
            config("a")
        );
    }

    #[test]
    fn nothing_readable_is_in_the_file() {
        let dir = std::env::temp_dir().join(format!("rr-config-{}", Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("vault.db");
        {
            let mut vault = Vault::open(&path).unwrap();
            vault
                .initialize_with_params(&password("master-pw"), params())
                .unwrap();
            store(&mut vault, NodeId::new(), &config("gizli-aciklama"), 1);
        }
        let bytes: Vec<u8> = std::fs::read_dir(&dir)
            .unwrap()
            .flat_map(|entry| std::fs::read(entry.unwrap().path()).unwrap())
            .collect();
        for secret in ["gizli-aciklama", "10.0.0.1", "cisco", "sw1"] {
            assert!(
                !bytes.windows(secret.len()).any(|w| w == secret.as_bytes()),
                "{secret}"
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn old_ones_go_but_never_the_last_whole_one() {
        let (mut vault, node) = vault();
        for n in 0..15 {
            store(&mut vault, node, &config(&n.to_string()), n);
        }
        let list = vault.device_configs().unwrap();
        assert_eq!((list.len(), list[9].taken_at), (KEEP_PER_DEVICE, 5));
        for n in 20..40 {
            let half = config(&n.to_string()).replace("\nend", "");
            store(&mut vault, node, &half, n);
        }
        let list = vault.device_configs().unwrap();
        assert_eq!(list.len(), KEEP_PER_DEVICE + 1);
        assert!(list[KEEP_PER_DEVICE].meta.complete);
        // A whole one is compared with the last whole one, not with a half.
        let again = store(&mut vault, node, &config("14"), 50);
        assert_eq!(again, StoredConfig::Same(list[KEEP_PER_DEVICE].id));
    }

    #[test]
    fn an_error_message_is_not_stored() {
        let (mut vault, node) = vault();
        let new = NewConfig {
            node,
            name: "sw1",
            host: "10.0.0.1",
            kind: ConfigKind::Cisco,
            text: "% Invalid input detected",
        };
        assert!(vault.store_device_config(&new, 1).is_err());
        assert!(!vault.has_device_configs().unwrap());
    }

    #[test]
    fn a_new_master_password_keeps_them_and_changes_their_key() {
        let (mut vault, node) = vault();
        store(&mut vault, node, &config("a"), 1);
        let old = vault.config_key().unwrap().unwrap();
        vault
            .change_password_with_params(&password("master-pw"), &password("another-pw"), params())
            .unwrap();
        let new = vault.config_key().unwrap().unwrap();
        assert_ne!(old.as_bytes(), new.as_bytes());
        let id = vault.device_configs().unwrap()[0].id;
        assert_eq!(
            vault.device_config_text(id).unwrap().unwrap().as_str(),
            config("a")
        );
        // Without a master password anyone with the file could read them.
        let refused = vault.remove_password_with_params(&password("another-pw"), params());
        assert!(matches!(refused, Err(StorageError::MasterPasswordRequired)));
        vault.delete_device_configs(&[id]).unwrap();
        vault
            .remove_password_with_params(&password("another-pw"), params())
            .unwrap();
        let new = NewConfig {
            node,
            name: "sw1",
            host: "10.0.0.1",
            kind: ConfigKind::Cisco,
            text: &config("a"),
        };
        assert!(matches!(
            vault.store_device_config(&new, 2),
            Err(StorageError::MasterPasswordRequired)
        ));
    }

    #[test]
    fn a_vault_reset_by_an_older_version_starts_again() {
        let (mut vault, node) = vault();
        store(&mut vault, node, &config("a"), 1);
        // Such a version deletes all credentials and does not know the table.
        vault.conn.execute("DELETE FROM credentials", []).unwrap();
        assert!(vault.device_configs().unwrap().is_empty());
        assert!(matches!(
            store(&mut vault, node, &config("b"), 2),
            StoredConfig::First(_)
        ));
        assert_eq!(vault.device_configs().unwrap().len(), 1);
    }

    #[test]
    fn a_backup_carries_the_newest_one_of_each_device() {
        let (mut vault, node) = vault();
        store(&mut vault, node, &config("a"), 1);
        store(&mut vault, node, &config("b"), 2);
        store(&mut vault, NodeId::new(), &config("gone"), 3);
        let payload = vault.backup_payload().unwrap();
        let [saved] = payload.device_configs.as_slice() else {
            panic!()
        };
        assert_eq!((saved.node, saved.taken_at), (node, 2));

        let (mut other, target) = self::vault();
        let added = other
            .restore_device_configs(&payload.device_configs, |id| (id == node).then_some(target))
            .unwrap();
        assert_eq!(added, 1);
        let list = other.device_configs().unwrap();
        assert_eq!((list[0].node_id, list[0].taken_at), (target, 2));
        assert_eq!(
            other
                .device_config_text(list[0].id)
                .unwrap()
                .unwrap()
                .as_str(),
            config("b")
        );
    }

    #[test]
    fn a_large_fleet_stays_small() {
        let (mut vault, _) = vault();
        let port = |n: usize| {
            format!("interface GigabitEthernet1/0/{n}\n description port {n}\n switchport access vlan {}\n spanning-tree portfast\n!\n", n % 7)
        };
        let text = format!(
            "hostname sw1\n{}end",
            (0..200).map(port).collect::<String>()
        );
        for n in 0..300 {
            store(&mut vault, NodeId::new(), &text, n);
        }
        let stored: usize = vault
            .device_configs()
            .unwrap()
            .iter()
            .map(|v| v.stored)
            .sum();
        assert!(stored * 8 < text.len() * 300, "{stored}");
    }
}
