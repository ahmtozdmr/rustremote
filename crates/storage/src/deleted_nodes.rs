//! Deleted hosts and folders, kept for some time so that a mistake can be undone.
//!
//! An entry holds everything that was deleted together, passwords included, and
//! is encrypted as a whole, also in a vault whose host list is plain. The key is
//! a credential of the vault, as in `device_configs` and for the same reason.

use rusqlite::{params, Connection, OptionalExtension};
use rustremote_core::settings::CredentialRef;
use rustremote_core::{ConnectionTree, Inheritable, Node, NodeId, NodeKind};
use rustremote_crypto::{decrypt, encrypt, MasterKey, SecretString};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::backup::BackupCredential;
use crate::device_configs::{data_key, new_data_key};
use crate::error::{Result, StorageError};
use crate::vault::{unix_timestamp_secs, Vault, OWN_CREDENTIAL_PREFIX};

/// Days after which a deleted host is gone for good.
pub const KEEP_DAYS: i64 = 30;
const DAY: i64 = 24 * 60 * 60;

/// Credential holding the key of the entries.
const KEY_REF: &str = "deleted-nodes-key";

/// What was deleted together.
#[derive(Serialize, Deserialize)]
struct Entry {
    /// The host or folder with everything in it.
    #[serde(with = "crate::stored")]
    branch: ConnectionTree,
    /// Passwords stored for these nodes themselves.
    credentials: Vec<BackupCredential>,
    /// The folders it was in, from the top.
    above: Vec<(NodeId, String)>,
    /// Place among its neighbours.
    index: usize,
}

/// A deleted host or folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedNode {
    /// Id of the entry.
    pub id: Uuid,
    /// When it was deleted, in Unix seconds.
    pub deleted_at: i64,
    /// The host or folder itself.
    pub node: Node,
    /// Name and address of the hosts in a deleted folder.
    pub hosts: Vec<(String, String)>,
    /// Names of the folders it was in, from the top.
    pub folders: Vec<String>,
    /// The folder it was in is still there, or it was in none.
    pub has_place: bool,
    /// Another entry, with which its folder was deleted.
    pub folder_entry: Option<Uuid>,
}

/// Where a deleted host or folder is again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RestoredNode {
    /// Its id in the tree.
    pub node: NodeId,
    /// It is in the folder it was in.
    pub in_place: bool,
}

fn aad(id: &str) -> Vec<u8> {
    format!("rustremote:deleted-node:{id}").into_bytes()
}

fn own_ref(node: &Node) -> Option<&CredentialRef> {
    match &node.settings().credential {
        Inheritable::Value(Some(cref)) if cref.0.starts_with(OWN_CREDENTIAL_PREFIX) => Some(cref),
        _ => None,
    }
}

fn read(key: &MasterKey, id: &str, blob: &[u8]) -> Result<Entry> {
    Ok(serde_json::from_slice(&decrypt(key, blob, &aad(id))?)?)
}

/// Give the entries a new key, as part of a new master password. One that cannot
/// be read goes: it must not be in the way of the new password.
pub(crate) fn change_key(conn: &Connection, master: &MasterKey) -> Result<()> {
    let Some(old) = data_key(conn, master, KEY_REF)? else {
        return Ok(());
    };
    let new = new_data_key(conn, master, KEY_REF)?;
    let rows: Vec<(String, Vec<u8>)> = conn
        .prepare("SELECT id, data FROM deleted_nodes")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<std::result::Result<_, _>>()?;
    for (id, blob) in rows {
        match decrypt(&old, &blob, &aad(&id)) {
            Ok(plain) => conn.execute(
                "UPDATE deleted_nodes SET data = ?2 WHERE id = ?1",
                params![id, encrypt(&new, &plain, &aad(&id))?],
            )?,
            Err(_) => conn.execute("DELETE FROM deleted_nodes WHERE id = ?1", params![id])?,
        };
    }
    Ok(())
}

impl Vault {
    /// Delete a host, or a folder with everything in it, and its own passwords.
    /// It can be had back with the returned id for [`KEEP_DAYS`].
    pub fn delete_node(&mut self, id: NodeId) -> Result<Uuid> {
        self.delete_node_at(id, unix_timestamp_secs())
    }

    fn delete_node_at(&mut self, id: NodeId, now: i64) -> Result<Uuid> {
        let mut tree = self.load_tree()?;
        let above = tree.ancestors(id)?;
        let index = tree
            .children(above.last().copied())?
            .iter()
            .position(|child| *child == id)
            .unwrap_or(0);
        let above = above
            .into_iter()
            .filter_map(|id| tree.get(id).map(|folder| (id, folder.name.clone())))
            .collect();
        let branch = tree.take(id)?;
        let refs: Vec<CredentialRef> = branch.nodes().filter_map(own_ref).cloned().collect();
        let mut credentials = Vec::new();
        for cref in &refs {
            if let Some(secret) = self.get_credential(cref)? {
                credentials.push(BackupCredential {
                    id: cref.0.clone(),
                    secret: secret.expose().to_owned(),
                });
            }
        }
        let entry = Entry {
            branch,
            credentials,
            above,
            index,
        };
        let plain = Zeroizing::new(serde_json::to_vec(&entry)?);

        let deleted = Uuid::new_v4();
        let name = deleted.to_string();
        self.atomically(|| {
            let master = self.key()?;
            let key = match data_key(&self.conn, master, KEY_REF)? {
                Some(key) => key,
                None => new_data_key(&self.conn, master, KEY_REF)?,
            };
            self.conn.execute(
                "INSERT INTO deleted_nodes (id, deleted_at, data) VALUES (?1, ?2, ?3)",
                params![name, now, encrypt(&key, &plain, &aad(&name))?],
            )?;
            self.write_tree(&tree, &[])?;
            for cref in &refs {
                self.delete_credential(cref)?;
            }
            self.purge_deleted(now)
        })?;
        Ok(deleted)
    }

    /// What was deleted in the last [`KEEP_DAYS`], the newest first.
    pub fn deleted_nodes(&self) -> Result<Vec<DeletedNode>> {
        self.deleted_nodes_at(unix_timestamp_secs())
    }

    fn deleted_nodes_at(&self, now: i64) -> Result<Vec<DeletedNode>> {
        self.purge_deleted(now)?;
        let Some(key) = data_key(&self.conn, self.key()?, KEY_REF)? else {
            return Ok(Vec::new());
        };
        let tree = self.load_tree()?;
        let rows: Vec<(String, i64, Vec<u8>)> = self
            .conn
            .prepare(
                "SELECT id, deleted_at, data FROM deleted_nodes \
                 ORDER BY deleted_at DESC, rowid DESC",
            )?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect::<std::result::Result<_, _>>()?;
        let mut entries = Vec::new();
        for (id, deleted_at, blob) in rows {
            // One damaged entry must not hide the others.
            match (Uuid::parse_str(&id), read(&key, &id, &blob)) {
                (Ok(id), Ok(entry)) => entries.push((id, deleted_at, entry)),
                (_, Err(err)) => tracing::warn!("vault: a deleted host cannot be read: {err}"),
                (Err(_), _) => tracing::warn!("vault: a deleted host has no id"),
            }
        }
        let list = entries.iter().filter_map(|(id, deleted_at, entry)| {
            let top = *entry.branch.roots().first()?;
            let node = entry.branch.get(top)?.clone();
            let parent = entry.above.last().map(|(id, _)| *id);
            let has_place = parent.is_none_or(|parent| tree.get(parent).is_some());
            // By their present names, if they are still there.
            let folders = match parent.map(|parent| (parent, tree.ancestors(parent))) {
                Some((parent, Ok(above))) => above
                    .into_iter()
                    .chain([parent])
                    .filter_map(|id| tree.get(id).map(|folder| folder.name.clone()))
                    .collect(),
                _ => entry.above.iter().map(|(_, name)| name.clone()).collect(),
            };
            let hosts = entry
                .branch
                .nodes()
                .filter_map(|inside| match &inside.kind {
                    NodeKind::Connection(host) if node.is_folder() => {
                        Some((inside.name.clone(), host.host.clone()))
                    }
                    _ => None,
                });
            Some(DeletedNode {
                id: *id,
                deleted_at: *deleted_at,
                hosts: hosts.collect(),
                folders,
                folder_entry: parent.filter(|_| !has_place).and_then(|parent| {
                    let holds =
                        |(_, _, other): &&(Uuid, i64, Entry)| other.branch.get(parent).is_some();
                    entries.iter().find(holds).map(|(id, ..)| *id)
                }),
                has_place,
                node,
            })
        });
        Ok(list.collect())
    }

    /// Put a deleted host or folder back, with its passwords and settings: where
    /// it was, or in the nearest folder above that is still there.
    pub fn restore_node(&mut self, deleted: Uuid) -> Result<RestoredNode> {
        let gone = || StorageError::InvalidData("no such deleted host".into());
        let name = deleted.to_string();
        let key = data_key(&self.conn, self.key()?, KEY_REF)?.ok_or_else(gone)?;
        let blob: Vec<u8> = self
            .conn
            .query_row(
                "SELECT data FROM deleted_nodes WHERE id = ?1",
                params![name],
                |row| row.get(0),
            )
            .optional()?
            .ok_or_else(gone)?;
        let mut entry = read(&key, &name, &blob)?;

        // New names: a backup restored since may use the old ones again.
        let mut secrets = Vec::new();
        let ids: Vec<NodeId> = entry.branch.nodes().map(|node| node.id).collect();
        for node in ids {
            let Some(node) = entry.branch.get_mut(node) else {
                continue;
            };
            let Some(old) = own_ref(node) else { continue };
            let found = entry.credentials.iter().find(|one| one.id == old.0);
            node.settings_mut().credential = found.map_or(Inheritable::Inherit, |found| {
                let new = CredentialRef(format!("{OWN_CREDENTIAL_PREFIX}{}", Uuid::new_v4()));
                secrets.push((new.clone(), SecretString::new(found.secret.clone())));
                Inheritable::Value(Some(new))
            });
        }

        let mut tree = self.load_tree()?;
        let old_parent = entry.above.last().map(|(id, _)| *id);
        let parent = entry
            .above
            .iter()
            .rev()
            .map(|(id, _)| *id)
            .find(|id| tree.get(*id).is_some_and(Node::is_folder));
        let in_place = parent == old_parent;
        let index = if in_place { entry.index } else { usize::MAX };
        let node = *tree
            .graft(entry.branch, parent, index)?
            .first()
            .ok_or_else(gone)?;
        self.atomically(|| {
            self.write_tree(&tree, &secrets)?;
            self.forget_deleted(&[deleted])
        })?;
        Ok(RestoredNode { node, in_place })
    }

    /// Delete these entries for good.
    pub fn forget_deleted(&self, entries: &[Uuid]) -> Result<()> {
        self.key()?;
        self.atomically(|| {
            for id in entries {
                self.conn.execute(
                    "DELETE FROM deleted_nodes WHERE id = ?1",
                    params![id.to_string()],
                )?;
            }
            Ok(())
        })
    }

    pub(crate) fn purge_deleted(&self, now: i64) -> Result<()> {
        self.conn.execute(
            "DELETE FROM deleted_nodes WHERE deleted_at <= ?1",
            params![now - KEEP_DAYS * DAY],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use rustremote_core::{Connection as Host, Protocol};
    use rustremote_crypto::KdfParams;

    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn secret(text: &str) -> SecretString {
        SecretString::new(text)
    }

    fn kdf(salt: u8) -> KdfParams {
        KdfParams::with_costs(1024, 1, 1, [salt; 16])
    }

    struct Sample {
        vault: Vault,
        site: NodeId,
        rack: NodeId,
        host: NodeId,
    }

    fn cref(name: &str) -> CredentialRef {
        CredentialRef(format!("{OWN_CREDENTIAL_PREFIX}{name}"))
    }

    /// `site` > `rack` > `before`, `host`, `after`; `rack` and `host` have passwords.
    fn sample() -> Sample {
        let mut vault = Vault::open_in_memory().unwrap();
        vault.initialize_with_params(&secret("pw"), kdf(1)).unwrap();
        let mut tree = ConnectionTree::new();
        let site = tree.add_folder(None, "site").unwrap();
        let rack = tree.add_folder(Some(site), "rack").unwrap();
        let mut add = |name: &str, address: &str| {
            let host = Host {
                host: address.into(),
                port: Some(2222),
                ..Host::default()
            };
            tree.add_connection(Some(rack), name, host).unwrap()
        };
        add("before", "10.0.0.1");
        let host = add("host", "10.0.0.2");
        add("after", "10.0.0.3");
        for (id, name) in [(rack, "rack"), (host, "host")] {
            let node = tree.get_mut(id).unwrap();
            node.settings_mut().credential = Inheritable::Value(Some(cref(name)));
        }
        let node = tree.get_mut(host).unwrap();
        node.settings_mut().protocol = Inheritable::Value(Protocol::Serial);
        node.is_favorite = true;
        tree.set_tags(host, ["tag"]).unwrap();
        let secrets = [
            (cref("rack"), secret("rack-pw")),
            (cref("host"), secret("host-pw")),
        ];
        vault.save_tree_with_credentials(&tree, &secrets).unwrap();
        Sample {
            vault,
            site,
            rack,
            host,
        }
    }

    fn password(vault: &Vault, id: NodeId) -> Option<String> {
        let tree = vault.load_tree().unwrap();
        let cref = own_ref(tree.get(id)?)?.clone();
        let secret = vault.get_credential(&cref).unwrap()?;
        Some(secret.expose().to_owned())
    }

    /// The tree without what is different by design: the names of the passwords.
    fn plain(vault: &Vault) -> ConnectionTree {
        let mut tree = vault.load_tree().unwrap();
        let ids: Vec<NodeId> = tree.nodes().map(|node| node.id).collect();
        for id in ids {
            tree.get_mut(id).unwrap().settings_mut().credential = Inheritable::Inherit;
        }
        tree
    }

    #[test]
    fn a_host_comes_back_as_it_was() {
        let Sample {
            mut vault, host, ..
        } = sample();
        let before = plain(&vault);
        let id = vault.delete_node(host).unwrap();
        assert!(vault.load_tree().unwrap().get(host).is_none());
        assert_eq!(
            vault.get_credential(&cref("host")).unwrap().map(|_| ()),
            None
        );

        let list = vault.deleted_nodes().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].id, list[0].node.name.as_str()), (id, "host"));
        assert_eq!(list[0].folders, ["site", "rack"]);
        assert!(list[0].has_place && list[0].hosts.is_empty());

        let back = vault.restore_node(id).unwrap();
        assert_eq!((back.node, back.in_place), (host, true));
        assert_eq!(plain(&vault), before);
        assert_eq!(password(&vault, host).as_deref(), Some("host-pw"));
        assert!(vault.deleted_nodes().unwrap().is_empty());
        assert!(vault.restore_node(id).is_err());
        assert_eq!(plain(&vault), before);
    }

    #[test]
    fn a_folder_comes_back_with_everything_in_it() {
        let Sample {
            mut vault,
            rack,
            host,
            ..
        } = sample();
        let before = plain(&vault);
        let id = vault.delete_node(rack).unwrap();
        let list = vault.deleted_nodes().unwrap();
        let mut hosts: Vec<_> = list[0].hosts.iter().map(|(name, _)| name).collect();
        hosts.sort();
        assert_eq!(hosts, ["after", "before", "host"]);
        vault.restore_node(id).unwrap();
        assert_eq!(plain(&vault), before);
        assert_eq!(password(&vault, rack).as_deref(), Some("rack-pw"));
        assert_eq!(password(&vault, host).as_deref(), Some("host-pw"));
    }

    #[test]
    fn a_host_whose_folder_is_gone_goes_to_the_nearest_one() {
        let Sample {
            mut vault,
            site,
            rack,
            host,
        } = sample();
        let before = plain(&vault);
        let of_host = vault.delete_node_at(host, NOW).unwrap();
        let of_rack = vault.delete_node_at(rack, NOW).unwrap();
        let list = vault.deleted_nodes_at(NOW).unwrap();
        assert_eq!((list[0].id, list[1].id), (of_rack, of_host));
        assert_eq!(
            (list[1].has_place, list[1].folder_entry),
            (false, Some(of_rack))
        );
        assert_eq!(list[1].folders, ["site", "rack"]);

        // The folder first, then everything is as before.
        vault.restore_node(of_rack).unwrap();
        assert!(vault.restore_node(of_host).unwrap().in_place);
        assert_eq!(plain(&vault), before);

        let of_host = vault.delete_node(host).unwrap();
        let of_rack = vault.delete_node(rack).unwrap();
        assert!(!vault.restore_node(of_host).unwrap().in_place);
        let tree = vault.load_tree().unwrap();
        assert_eq!(tree.get(host).unwrap().parent, Some(site));
        vault.restore_node(of_rack).unwrap();

        let of_host = vault.delete_node(host).unwrap();
        vault.delete_node(site).unwrap();
        assert!(!vault.restore_node(of_host).unwrap().in_place);
        assert_eq!(vault.load_tree().unwrap().roots(), [host]);
    }

    #[test]
    fn a_host_that_is_there_again_is_not_overwritten() {
        let Sample {
            mut vault, host, ..
        } = sample();
        // As after restoring a backup from before.
        let tree = vault.load_tree().unwrap();
        let id = vault.delete_node(host).unwrap();
        vault
            .save_tree_with_credentials(&tree, &[(cref("host"), secret("newer"))])
            .unwrap();
        let copy = vault.restore_node(id).unwrap().node;
        assert_ne!(copy, host);
        assert_eq!(password(&vault, host).as_deref(), Some("newer"));
        assert_eq!(password(&vault, copy).as_deref(), Some("host-pw"));
    }

    #[test]
    fn it_ends_after_thirty_days_or_by_hand() {
        let Sample {
            mut vault,
            rack,
            host,
            ..
        } = sample();
        vault.delete_node_at(host, NOW).unwrap();
        let end = NOW + KEEP_DAYS * DAY;
        assert_eq!(vault.deleted_nodes_at(end - 1).unwrap().len(), 1);
        assert_eq!(vault.deleted_nodes_at(end).unwrap().len(), 0);

        let id = vault.delete_node(rack).unwrap();
        vault.forget_deleted(&[id]).unwrap();
        assert!(vault.restore_node(id).is_err());
        let rows: i64 = vault
            .conn
            .query_row("SELECT count(*) FROM deleted_nodes", [], |row| row.get(0))
            .unwrap();
        assert_eq!(rows, 0);

        // Also when nobody opens the window.
        let site = vault.load_tree().unwrap().roots()[0];
        vault.delete_node(site).unwrap();
        vault
            .conn
            .execute("UPDATE deleted_nodes SET deleted_at = 5", [])
            .unwrap();
        vault.lock();
        vault.unlock(&secret("pw")).unwrap();
        let rows: i64 = vault
            .conn
            .query_row("SELECT count(*) FROM deleted_nodes", [], |row| row.get(0))
            .unwrap();
        assert_eq!(rows, 0);
    }

    #[test]
    fn entries_follow_the_master_password_and_tell_nothing() {
        let Sample {
            mut vault, host, ..
        } = sample();
        // The host list of an old vault is plain, an entry never is.
        vault
            .write_covered(vault.master_key().unwrap(), false)
            .unwrap();
        let id = vault.delete_node(host).unwrap();
        let blob: Vec<u8> = vault
            .conn
            .query_row("SELECT data FROM deleted_nodes", [], |row| row.get(0))
            .unwrap();
        for text in ["host", "10.0.0.2", "host-pw"] {
            assert!(!blob.windows(text.len()).any(|part| part == text.as_bytes()));
        }
        vault
            .change_password_with_params(&secret("pw"), &secret("new"), kdf(2))
            .unwrap();
        vault.lock();
        assert!(matches!(vault.deleted_nodes(), Err(StorageError::Locked)));
        assert!(matches!(vault.restore_node(id), Err(StorageError::Locked)));
        assert!(matches!(
            vault.delete_node(host),
            Err(StorageError::Locked | StorageError::Core(_))
        ));
        assert!(matches!(
            vault.forget_deleted(&[id]),
            Err(StorageError::Locked)
        ));
        vault.unlock(&secret("new")).unwrap();
        assert!(vault.is_unlocked(), "{:?}", vault.changes());
        vault
            .remove_password_with_params(&secret("new"), kdf(3))
            .unwrap();
        vault.restore_node(id).unwrap();
        assert_eq!(password(&vault, host).as_deref(), Some("host-pw"));
    }

    #[test]
    fn a_damaged_entry_is_in_nobodys_way() {
        let Sample {
            mut vault,
            host,
            rack,
            ..
        } = sample();
        let broken = vault.delete_node(host).unwrap();
        let good = vault.delete_node(rack).unwrap();
        vault
            .conn
            .execute(
                "UPDATE deleted_nodes SET data = x'0102' WHERE id = ?1",
                params![broken.to_string()],
            )
            .unwrap();
        let ids = |vault: &Vault| -> Vec<Uuid> {
            let list = vault.deleted_nodes().unwrap();
            list.into_iter().map(|one| one.id).collect()
        };
        assert_eq!(ids(&vault), [good]);
        let before = vault.load_tree().unwrap();
        assert!(vault.restore_node(broken).is_err());
        assert_eq!(vault.load_tree().unwrap(), before);
        vault
            .change_password_with_params(&secret("pw"), &secret("new"), kdf(2))
            .unwrap();
        assert_eq!(ids(&vault), [good]);
    }

    #[test]
    fn nothing_is_deleted_when_it_cannot_be_kept() {
        let Sample {
            mut vault, host, ..
        } = sample();
        let before = vault.load_tree().unwrap();
        vault
            .conn
            .execute_batch(
                "CREATE TRIGGER stop BEFORE INSERT ON deleted_nodes \
                 BEGIN SELECT RAISE(ABORT, 'no space'); END;",
            )
            .unwrap();
        assert!(vault.delete_node(host).is_err());
        assert_eq!(vault.load_tree().unwrap(), before);
        assert_eq!(password(&vault, host).as_deref(), Some("host-pw"));
    }
}
