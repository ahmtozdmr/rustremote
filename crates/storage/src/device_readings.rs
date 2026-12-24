//! What switches and firewalls answered to a few reading commands: before and
//! after a change, and for the inventory.
//!
//! The answers are stored as they came and are understood when they are shown,
//! so a later version of the app can read more of them. Compressed and
//! encrypted with a key of their own, for the same reason as the configurations.
//! They hold no passwords, so a vault without a master password may have them.

use rusqlite::{params, Connection, OptionalExtension};
use rustremote_core::device_config::ConfigKind;
use rustremote_core::{ConnectionTree, NodeId};
use rustremote_crypto::{decrypt, encrypt, MasterKey};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::device_configs::{data_key, new_data_key, pack, unpack};
use crate::error::{Result, StorageError};
use crate::vault::Vault;

/// Checks kept; the oldest ones go.
pub const KEEP_CHECKS: usize = 20;

/// Credential holding the key of the readings.
const KEY_REF: &str = "device-reading-key";
/// The set of the inventory, next to those of the checks.
const INVENTORY: Uuid = Uuid::nil();

/// When a reading was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    /// Before the change.
    Before,
    /// After it.
    After,
}

impl Phase {
    fn number(self) -> i64 {
        match self {
            Self::Before => 0,
            Self::After => 1,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Meta {
    kind: ConfigKind,
    name: String,
    host: String,
}

/// A device that was read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadDevice {
    /// The connection it was read with.
    pub node_id: NodeId,
    /// Before or after a change.
    pub phase: Phase,
    /// When, in Unix seconds.
    pub taken_at: i64,
    /// Kind of the device.
    pub kind: ConfigKind,
    /// Name of the connection then.
    pub name: String,
    /// Address it was read from.
    pub host: String,
}

/// One command and what was answered.
pub type Answer = (String, String);

/// A check of devices before and after a change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceCheck {
    /// Its id.
    pub id: Uuid,
    /// What the person called it.
    pub name: String,
    /// When it was started, in Unix seconds.
    pub created_at: i64,
    /// What was read for it.
    pub devices: Vec<ReadDevice>,
}

fn name_aad(id: &str) -> Vec<u8> {
    format!("rustremote:device-check:{id}:name").into_bytes()
}

fn aad(set: &str, node: &str, phase: i64, part: &str) -> Vec<u8> {
    format!("rustremote:device-reading:{set}:{node}:{phase}:{part}").into_bytes()
}

fn broken(what: impl std::fmt::Display) -> StorageError {
    StorageError::InvalidData(format!("device reading: {what}"))
}

/// Give the readings a new key, as part of a new master password.
pub(crate) fn change_key(conn: &Connection, master: &MasterKey) -> Result<()> {
    let Some(old) = data_key(conn, master, KEY_REF)? else {
        return Ok(());
    };
    let new = new_data_key(conn, master, KEY_REF)?;
    let again = |blob: &[u8], aad: &[u8]| encrypt(&new, &decrypt(&old, blob, aad)?, aad);
    let checks: Vec<(String, Vec<u8>)> = conn
        .prepare("SELECT id, name FROM device_checks")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<std::result::Result<_, _>>()?;
    for (id, name) in checks {
        conn.execute(
            "UPDATE device_checks SET name = ?1 WHERE id = ?2",
            params![again(&name, &name_aad(&id))?, id],
        )?;
    }
    let rows: Vec<(i64, String, String, i64)> = conn
        .prepare("SELECT rowid, set_id, node_id, phase FROM device_readings")?
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<std::result::Result<_, _>>()?;
    for (row, set, node, phase) in rows {
        let (meta, data): (Vec<u8>, Vec<u8>) = conn.query_row(
            "SELECT meta, data FROM device_readings WHERE rowid = ?1",
            params![row],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        conn.execute(
            "UPDATE device_readings SET meta = ?1, data = ?2 WHERE rowid = ?3",
            params![
                again(&meta, &aad(&set, &node, phase, "meta"))?,
                again(&data, &aad(&set, &node, phase, "data"))?,
                row
            ],
        )?;
    }
    Ok(())
}

impl Vault {
    fn reading_key(&self) -> Result<Option<MasterKey>> {
        data_key(&self.conn, self.key()?, KEY_REF)
    }

    /// The key for new readings; made with the first one.
    fn reading_key_for_writing(&self) -> Result<MasterKey> {
        if let Some(key) = self.reading_key()? {
            return Ok(key);
        }
        // Whatever is there without a key can never be read again.
        self.conn
            .execute_batch("DELETE FROM device_checks; DELETE FROM device_readings;")?;
        new_data_key(&self.conn, self.key()?, KEY_REF)
    }

    /// Start a check. The oldest ones beyond [`KEEP_CHECKS`] are deleted.
    pub fn add_device_check(&mut self, name: &str, now: i64) -> Result<Uuid> {
        let tx = self.conn.unchecked_transaction()?;
        let key = self.reading_key_for_writing()?;
        let id = Uuid::new_v4();
        let text = id.to_string();
        tx.execute(
            "INSERT INTO device_checks (id, created_at, name) VALUES (?1, ?2, ?3)",
            params![text, now, encrypt(&key, name.as_bytes(), &name_aad(&text))?],
        )?;
        tx.execute(
            "DELETE FROM device_checks WHERE id NOT IN \
             (SELECT id FROM device_checks ORDER BY created_at DESC, rowid DESC LIMIT ?1)",
            params![KEEP_CHECKS as i64],
        )?;
        tx.execute(
            "DELETE FROM device_readings WHERE set_id <> ?1 \
             AND set_id NOT IN (SELECT id FROM device_checks)",
            params![INVENTORY.to_string()],
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// The checks, the newest first.
    pub fn device_checks(&self) -> Result<Vec<DeviceCheck>> {
        let Some(key) = self.reading_key()? else {
            return Ok(Vec::new());
        };
        let rows: Vec<(String, i64, Vec<u8>)> = self
            .conn
            .prepare(
                "SELECT id, created_at, name FROM device_checks \
                 ORDER BY created_at DESC, rowid DESC",
            )?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect::<std::result::Result<_, _>>()?;
        rows.into_iter()
            .map(|(id, created_at, name)| {
                let name = decrypt(&key, &name, &name_aad(&id))?;
                let id = Uuid::parse_str(&id).map_err(broken)?;
                Ok(DeviceCheck {
                    id,
                    name: String::from_utf8_lossy(&name).into_owned(),
                    created_at,
                    devices: self.read_devices(&key, id)?,
                })
            })
            .collect()
    }

    fn read_devices(&self, key: &MasterKey, set: Uuid) -> Result<Vec<ReadDevice>> {
        let set = set.to_string();
        let mut stmt = self.conn.prepare(
            "SELECT node_id, phase, taken_at, meta FROM device_readings \
             WHERE set_id = ?1 ORDER BY phase, taken_at, node_id",
        )?;
        let rows = stmt.query_map(params![set], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, Vec<u8>>(3)?,
            ))
        })?;
        let mut devices = Vec::new();
        for row in rows {
            let (node, phase, taken_at, meta) = row?;
            let meta = decrypt(key, &meta, &aad(&set, &node, phase, "meta"))?;
            let meta: Meta = serde_json::from_slice(&meta)?;
            devices.push(ReadDevice {
                node_id: NodeId(Uuid::parse_str(&node).map_err(broken)?),
                phase: if phase == 0 {
                    Phase::Before
                } else {
                    Phase::After
                },
                taken_at,
                kind: meta.kind,
                name: meta.name,
                host: meta.host,
            });
        }
        Ok(devices)
    }

    fn answers(&self, set: Uuid, node: NodeId, phase: Phase) -> Result<Option<Vec<Answer>>> {
        let Some(key) = self.reading_key()? else {
            return Ok(None);
        };
        let (set, node, phase) = (set.to_string(), node.0.to_string(), phase.number());
        let data: Option<Vec<u8>> = self
            .conn
            .query_row(
                "SELECT data FROM device_readings \
                 WHERE set_id = ?1 AND node_id = ?2 AND phase = ?3",
                params![set, node, phase],
                |row| row.get(0),
            )
            .optional()?;
        let Some(data) = data else { return Ok(None) };
        let text = unpack(&decrypt(&key, &data, &aad(&set, &node, phase, "data"))?)?;
        Ok(Some(serde_json::from_str(&text)?))
    }

    fn put_answers(&self, set: Uuid, device: &ReadDevice, answers: &[Answer]) -> Result<()> {
        let key = self.reading_key_for_writing()?;
        let (set, node) = (set.to_string(), device.node_id.0.to_string());
        let phase = device.phase.number();
        let meta = serde_json::to_vec(&Meta {
            kind: device.kind,
            name: device.name.clone(),
            host: device.host.clone(),
        })?;
        let data = pack(&serde_json::to_string(answers)?)?;
        self.conn.execute(
            "INSERT OR REPLACE INTO device_readings \
             (set_id, node_id, phase, taken_at, meta, data) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                set,
                node,
                phase,
                device.taken_at,
                encrypt(&key, &meta, &aad(&set, &node, phase, "meta"))?,
                encrypt(&key, &data, &aad(&set, &node, phase, "data"))?,
            ],
        )?;
        Ok(())
    }

    /// Store what a device answered for a check; replaces an earlier reading of
    /// the same phase. `false` if the check was deleted meanwhile.
    pub fn put_check_reading(
        &mut self,
        check: Uuid,
        device: &ReadDevice,
        answers: &[Answer],
    ) -> Result<bool> {
        let there: bool = self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM device_checks WHERE id = ?1)",
            params![check.to_string()],
            |row| row.get(0),
        )?;
        if there {
            self.put_answers(check, device, answers)?;
        }
        Ok(there)
    }

    /// What a device answered for a check.
    pub fn check_answers(
        &self,
        check: Uuid,
        node: NodeId,
        phase: Phase,
    ) -> Result<Option<Vec<Answer>>> {
        self.answers(check, node, phase)
    }

    /// Delete a check with its readings.
    pub fn delete_device_check(&mut self, id: Uuid) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        let id = id.to_string();
        tx.execute("DELETE FROM device_checks WHERE id = ?1", params![id])?;
        tx.execute("DELETE FROM device_readings WHERE set_id = ?1", params![id])?;
        tx.commit()?;
        Ok(())
    }

    /// Store what a device answered for the inventory, instead of the last
    /// answer. Devices that are no longer in `tree` leave the inventory; it may
    /// hold more devices than the vault does.
    pub fn put_inventory(
        &mut self,
        device: &ReadDevice,
        answers: &[Answer],
        tree: &ConnectionTree,
    ) -> Result<()> {
        let gone: Vec<NodeId> = self
            .inventory()?
            .iter()
            .map(|known| known.node_id)
            .filter(|id| *id != device.node_id && tree.get(*id).is_none())
            .collect();
        let tx = self.conn.unchecked_transaction()?;
        self.put_answers(INVENTORY, device, answers)?;
        for id in gone {
            tx.execute(
                "DELETE FROM device_readings WHERE set_id = ?1 AND node_id = ?2",
                params![INVENTORY.to_string(), id.0.to_string()],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The devices of the inventory.
    pub fn inventory(&self) -> Result<Vec<ReadDevice>> {
        match self.reading_key()? {
            Some(key) => self.read_devices(&key, INVENTORY),
            None => Ok(Vec::new()),
        }
    }

    /// What a device answered for the inventory.
    pub fn inventory_answers(&self, node: NodeId) -> Result<Option<Vec<Answer>>> {
        self.answers(INVENTORY, node, Phase::Before)
    }

    /// Take devices out of the inventory.
    pub fn delete_inventory(&mut self, nodes: &[NodeId]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        for node in nodes {
            tx.execute(
                "DELETE FROM device_readings WHERE set_id = ?1 AND node_id = ?2",
                params![INVENTORY.to_string(), node.0.to_string()],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use rustremote_core::{Connection as Host, ConnectionTree};
    use rustremote_crypto::{KdfParams, SecretString};

    use super::*;

    fn params() -> KdfParams {
        KdfParams::with_costs(1024, 1, 1, [7; 16])
    }

    fn vault() -> (Vault, NodeId) {
        let mut vault = Vault::open_in_memory().unwrap();
        vault
            .initialize_with_params(&SecretString::new("master-pw"), params())
            .unwrap();
        let mut tree = ConnectionTree::new();
        let node = tree.add_connection(None, "sw1", Host::default()).unwrap();
        vault.save_tree(&tree).unwrap();
        (vault, node)
    }

    fn device(node_id: NodeId, phase: Phase, taken_at: i64) -> ReadDevice {
        ReadDevice {
            node_id,
            phase,
            taken_at,
            kind: ConfigKind::Cisco,
            name: "sw1".into(),
            host: "10.0.0.1".into(),
        }
    }

    fn answer(text: &str) -> Vec<Answer> {
        vec![("show version".into(), text.into())]
    }

    #[test]
    fn a_check_holds_what_was_read_before_and_after() {
        let (mut vault, node) = vault();
        assert!(vault.device_checks().unwrap().is_empty());
        let id = vault.add_device_check("gece işi", 10).unwrap();
        let (before, after) = (
            device(node, Phase::Before, 11),
            device(node, Phase::After, 20),
        );
        assert!(vault.put_check_reading(id, &before, &answer("a")).unwrap());
        assert!(vault.put_check_reading(id, &after, &answer("x")).unwrap());
        assert!(vault.put_check_reading(id, &after, &answer("b")).unwrap());
        let [check] = vault.device_checks().unwrap().try_into().unwrap();
        assert_eq!((check.id, check.name.as_str()), (id, "gece işi"));
        assert_eq!(check.devices, [before.clone(), after]);
        let read = |phase| vault.check_answers(id, node, phase).unwrap();
        assert_eq!(read(Phase::Before), Some(answer("a")));
        assert_eq!(read(Phase::After), Some(answer("b")), "read again");
        assert!(vault.inventory().unwrap().is_empty());

        vault.delete_device_check(id).unwrap();
        assert!(vault.device_checks().unwrap().is_empty());
        assert_eq!(vault.check_answers(id, node, Phase::Before).unwrap(), None);
        assert!(!vault.put_check_reading(id, &before, &answer("a")).unwrap());
    }

    #[test]
    fn old_checks_go_and_the_inventory_stays() {
        let (mut vault, node) = vault();
        let mine = device(node, Phase::Before, 1);
        let tree = vault.load_tree().unwrap();
        vault
            .put_inventory(&mine, &answer("inventory"), &tree)
            .unwrap();
        for n in 0..KEEP_CHECKS + 3 {
            let id = vault.add_device_check(&n.to_string(), n as i64).unwrap();
            vault.put_check_reading(id, &mine, &answer("a")).unwrap();
        }
        let checks = vault.device_checks().unwrap();
        assert_eq!((checks.len(), checks[0].name.as_str()), (KEEP_CHECKS, "22"));
        let rows: i64 = vault
            .conn
            .query_row("SELECT count(*) FROM device_readings", [], |row| row.get(0))
            .unwrap();
        assert_eq!(rows, KEEP_CHECKS as i64 + 1);
        assert_eq!(
            vault.inventory_answers(node).unwrap(),
            Some(answer("inventory"))
        );
    }

    #[test]
    fn devices_that_are_gone_leave_the_inventory() {
        let (mut vault, node) = vault();
        let gone = NodeId::new();
        for node in [gone, node] {
            let device = device(node, Phase::Before, 1);
            let tree = vault.load_tree().unwrap();
            vault.put_inventory(&device, &answer("a"), &tree).unwrap();
        }
        let nodes: Vec<_> = vault
            .inventory()
            .unwrap()
            .iter()
            .map(|d| d.node_id)
            .collect();
        assert_eq!(nodes, [node]);

        // A device of a team list is in the tree, but not in the vault.
        let mut tree = vault.load_tree().unwrap();
        let team = tree.add_folder(None, "team").unwrap();
        for id in [team, node] {
            let device = device(id, Phase::Before, 2);
            vault.put_inventory(&device, &answer("b"), &tree).unwrap();
        }
        assert_eq!(vault.inventory().unwrap().len(), 2);
        vault.delete_inventory(&[team]).unwrap();
        vault.delete_inventory(&[node]).unwrap();
        assert!(vault.inventory().unwrap().is_empty());
    }

    #[test]
    fn a_new_master_password_or_none_keeps_them() {
        let (mut vault, node) = vault();
        let id = vault.add_device_check("değişiklik", 1).unwrap();
        let mine = device(node, Phase::Before, 1);
        vault.put_check_reading(id, &mine, &answer("a")).unwrap();
        let tree = vault.load_tree().unwrap();
        vault.put_inventory(&mine, &answer("b"), &tree).unwrap();
        let old = vault.reading_key().unwrap().unwrap();
        vault
            .change_password_with_params(
                &SecretString::new("master-pw"),
                &SecretString::new("another-pw"),
                params(),
            )
            .unwrap();
        assert_ne!(
            old.as_bytes(),
            vault.reading_key().unwrap().unwrap().as_bytes()
        );
        vault
            .remove_password_with_params(&SecretString::new("another-pw"), params())
            .unwrap();
        assert_eq!(vault.device_checks().unwrap()[0].name, "değişiklik");
        assert_eq!(
            vault.check_answers(id, node, Phase::Before).unwrap(),
            Some(answer("a"))
        );
        assert_eq!(vault.inventory_answers(node).unwrap(), Some(answer("b")));

        // Reset by a version that does not know the tables.
        vault.conn.execute("DELETE FROM credentials", []).unwrap();
        assert!(vault.device_checks().unwrap().is_empty());
        assert!(vault.inventory().unwrap().is_empty());
        let tree = vault.load_tree().unwrap();
        vault.put_inventory(&mine, &answer("c"), &tree).unwrap();
        assert!(vault.device_checks().unwrap().is_empty());
        assert_eq!(vault.inventory().unwrap().len(), 1);
    }

    #[test]
    fn nothing_readable_is_in_the_file() {
        let dir = std::env::temp_dir().join(format!("rr-reading-{}", Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        {
            let mut vault = Vault::open(dir.join("vault.db")).unwrap();
            vault
                .initialize_with_params(&SecretString::new("master-pw"), params())
                .unwrap();
            let id = vault.add_device_check("gizli-ad", 1).unwrap();
            let mine = device(NodeId::new(), Phase::Before, 1);
            let text = answer("gizli-komsu");
            vault.put_check_reading(id, &mine, &text).unwrap();
        }
        let bytes: Vec<u8> = std::fs::read_dir(&dir)
            .unwrap()
            .flat_map(|entry| std::fs::read(entry.unwrap().path()).unwrap())
            .collect();
        for secret in ["gizli-ad", "gizli-komsu", "10.0.0.1", "cisco"] {
            assert!(
                !bytes.windows(secret.len()).any(|w| w == secret.as_bytes()),
                "{secret}"
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rules_are_encrypted_and_part_of_a_backup() {
        use rustremote_core::config_search::{AuditRule, AuditRules, RulePart};
        let (mut vault, _) = vault();
        assert_eq!(vault.audit_rules().unwrap(), AuditRules::default());
        let part = RulePart {
            must: vec!["ntp server *".into()],
            must_not: Vec::new(),
        };
        let rules = AuditRules {
            off: vec!["http".into()],
            own: vec![AuditRule {
                id: Uuid::new_v4().to_string(),
                name: "Saat".into(),
                parts: [(ConfigKind::Cisco, part)].into(),
            }],
        };
        vault.set_audit_rules(&rules).unwrap();
        assert_eq!(vault.audit_rules().unwrap(), rules);
        let payload = vault.backup_payload().unwrap();
        assert_eq!(
            (&payload.audit_rules, payload.counts().audit_rules),
            (&rules, 1)
        );
        vault.lock();
        assert!(vault.audit_rules().is_err());
    }
}
