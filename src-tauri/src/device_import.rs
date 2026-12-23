//! What an import into the device password list would change.
//!
//! The plan is built twice, for the preview and again for the import itself, so
//! that no password waits in memory while the person looks at the preview.

use std::collections::{HashMap, HashSet};

use rustremote_core::device_passwords::{Address, LoginKey, LoginProtocol};
use rustremote_core::{ConnectionTree, DeviceLogin, NodeKind};
use rustremote_crypto::SecretString;
use rustremote_importer::{DeviceRow, DeviceRows};
use rustremote_storage::Vault;
use serde::Serialize;

use crate::error::AppResult;

/// What happens to a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    /// Not in the list yet.
    New,
    /// In the list with another password or host name.
    Changed,
    /// Already in the list.
    Same,
    /// Another row has a different password for the same address, protocol and
    /// user. None of them is imported: which one is right is not guessed.
    Conflict,
}

/// A row in the preview. Carries no password.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    /// Row number in the file.
    pub line: usize,
    /// IP address.
    pub ip: Option<String>,
    /// Host name.
    pub host: Option<String>,
    /// Connections it is for.
    pub protocol: Option<LoginProtocol>,
    /// User name.
    pub username: String,
    /// What happens to it.
    pub status: Status,
    /// Connections of the tree it applies to.
    pub hosts: usize,
    /// The address has several rows for all protocols: one should be chosen.
    pub repeated: bool,
    /// The password was stored as a number.
    pub number: bool,
    /// The password starts or ends with white space.
    pub spaces: bool,
}

/// The planned import.
pub struct Plan {
    /// Usable rows.
    pub items: Vec<Item>,
    /// Entries of the list that are not in the file.
    pub missing: Vec<DeviceLogin>,
    /// Connections of the tree that will find a login in the list.
    pub covered: usize,
    /// Entries to store.
    pub save: Vec<(DeviceLogin, Option<SecretString>)>,
}

/// Connections of a tree by address.
pub struct Hosts(HashMap<Address, Vec<LoginProtocol>>);

impl Hosts {
    /// Collect the addresses of all connections.
    pub fn of(tree: &ConnectionTree) -> AppResult<Self> {
        let mut hosts: HashMap<Address, Vec<LoginProtocol>> = HashMap::new();
        for node in tree.nodes() {
            let NodeKind::Connection(conn) = &node.kind else {
                continue;
            };
            let protocol = LoginProtocol::of(tree.resolve_settings(node.id)?.protocol);
            if let (Some(address), Some(protocol)) = (Address::parse(&conn.host), protocol) {
                hosts.entry(address).or_default().push(protocol);
            }
        }
        Ok(Self(hosts))
    }

    /// Number of connections an entry is for.
    pub fn count(&self, entry: &DeviceLogin) -> usize {
        let addresses = [
            entry.ip.map(Address::Ip),
            entry.host.clone().map(Address::Name),
        ];
        let found = addresses.into_iter().flatten();
        found
            .filter_map(|address| self.0.get(&address))
            .flatten()
            .filter(|p| entry.protocol.is_none_or(|wanted| wanted == **p))
            .count()
    }

    fn covered(&self, entries: &[&DeviceLogin]) -> usize {
        let mut found: HashSet<(Address, Option<LoginProtocol>)> = HashSet::new();
        for entry in entries {
            for address in [
                entry.ip.map(Address::Ip),
                entry.host.clone().map(Address::Name),
            ] {
                found.extend(address.map(|a| (a, entry.protocol)));
            }
        }
        self.0
            .iter()
            .map(|(address, protocols)| {
                let has = |p: Option<LoginProtocol>| found.contains(&(address.clone(), p));
                protocols
                    .iter()
                    .filter(|p| has(None) || has(Some(**p)))
                    .count()
            })
            .sum()
    }
}

/// Rows without a protocol take the one chosen for them in an earlier import:
/// the same address and user, or also the same password when that has several.
fn earlier_protocol(
    vault: &Vault,
    known: &[&DeviceLogin],
    row: &DeviceRow,
) -> AppResult<Option<LoginProtocol>> {
    let of_user: Vec<_> = known
        .iter()
        .filter(|e| e.username == row.login.username)
        .collect();
    if of_user.iter().any(|e| e.protocol.is_none()) {
        return Ok(None);
    }
    if let [only] = of_user.as_slice() {
        return Ok(only.protocol);
    }
    let mut found = None;
    for entry in of_user {
        if same_password(vault, entry, row)? {
            if found.is_some() {
                return Ok(None);
            }
            found = entry.protocol;
        }
    }
    Ok(found)
}

fn same_password(vault: &Vault, entry: &DeviceLogin, row: &DeviceRow) -> AppResult<bool> {
    let stored = vault.device_password(entry.id)?;
    Ok(stored.is_some_and(|s| s.expose() == row.password.as_str()))
}

/// Compare the rows of a file with the list. `chosen` holds the protocols picked
/// in the preview, by row number.
pub fn plan(
    vault: &Vault,
    tree: &ConnectionTree,
    mut rows: DeviceRows,
    chosen: &HashMap<usize, LoginProtocol>,
) -> AppResult<Plan> {
    let known = vault.device_logins()?;
    let mut by_address: HashMap<Address, Vec<&DeviceLogin>> = HashMap::new();
    for entry in &known {
        by_address.entry(entry.address()).or_default().push(entry);
    }
    for row in &mut rows.rows {
        if row.login.protocol.is_none() {
            row.login.protocol = match (chosen.get(&row.line), by_address.get(&row.login.address()))
            {
                (Some(protocol), _) => Some(*protocol),
                (None, Some(known)) => earlier_protocol(vault, known, row)?,
                (None, None) => None,
            };
        }
    }

    let mut open_rows: HashMap<Address, HashSet<&str>> = HashMap::new();
    let mut by_key: HashMap<LoginKey, Vec<&DeviceRow>> = HashMap::new();
    for row in &rows.rows {
        if row.login.protocol.is_none() {
            let users = open_rows.entry(row.login.address()).or_default();
            users.insert(&row.login.username);
        }
        by_key.entry(row.login.key()).or_default().push(row);
    }

    let hosts = Hosts::of(tree)?;
    let mut plan = Plan {
        items: Vec::new(),
        missing: Vec::new(),
        covered: 0,
        save: Vec::new(),
    };
    let mut done: HashSet<LoginKey> = HashSet::new();
    for row in &rows.rows {
        let key = row.login.key();
        let same_key = by_key.get(&key).map_or(&[][..], Vec::as_slice);
        let conflict = same_key.iter().any(|r| r.password != row.password);
        // The same row twice is one entry.
        if !conflict && !done.insert(key.clone()) {
            continue;
        }
        let entry = known.iter().find(|e| e.key() == key);
        let mut login = row.login.clone();
        if let Some(entry) = entry {
            login.id = entry.id;
            login.host = login.host.or_else(|| entry.host.clone());
        }
        let same_password = match entry {
            Some(entry) => same_password(vault, entry, row)?,
            None => false,
        };
        let status = match entry {
            _ if conflict => Status::Conflict,
            None => Status::New,
            Some(entry) if same_password && *entry == login => Status::Same,
            Some(_) => Status::Changed,
        };
        let users = open_rows.get(&login.address()).map_or(0, HashSet::len);
        plan.items.push(Item {
            line: row.line,
            ip: login.ip.map(|ip| ip.to_string()),
            host: login.host.clone(),
            protocol: login.protocol,
            username: login.username.clone(),
            status,
            hosts: hosts.count(&login),
            repeated: login.protocol.is_none() && users > 1,
            number: row.number,
            spaces: row.spaces,
        });
        if matches!(status, Status::New | Status::Changed) {
            let password = (!same_password).then(|| SecretString::new(row.password.as_str()));
            plan.save.push((login, password));
        }
    }
    plan.missing = known
        .iter()
        .filter(|e| !by_key.contains_key(&e.key()))
        .cloned()
        .collect();
    let after: Vec<&DeviceLogin> = known
        .iter()
        .chain(plan.save.iter().map(|(e, _)| e))
        .collect();
    plan.covered = hosts.covered(&after);
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustremote_core::Connection;
    use rustremote_importer::read_device_table;

    fn rows(csv: &str) -> DeviceRows {
        let csv = format!("ip,host,protokol,user,password\n{csv}");
        let table = read_device_table(csv.as_bytes(), None).unwrap();
        table.logins(&table.suggested())
    }

    fn tree(hosts: &[&str]) -> ConnectionTree {
        let mut tree = ConnectionTree::new();
        for host in hosts {
            let connection = Connection {
                host: (*host).into(),
                ..Connection::default()
            };
            tree.add_connection(None, *host, connection).unwrap();
        }
        tree
    }

    fn text(plan: &Plan) -> Vec<String> {
        plan.items
            .iter()
            .map(|i| {
                format!(
                    "{} {} {:?} {:?} {}{}",
                    i.line,
                    i.username,
                    i.protocol,
                    i.status,
                    i.hosts,
                    if i.repeated { " repeated" } else { "" }
                )
            })
            .collect()
    }

    #[test]
    fn importing_again_shows_only_differences() {
        let mut vault = Vault::open_in_memory().unwrap();
        vault.initialize(&SecretString::new("master")).unwrap();
        let tree = tree(&["192.0.2.5", "192.0.2.6", "pve9", "192.0.2.99"]);
        let first = "192.0.2.5,pve5,,root,a\n\
                     192.0.2.5,pve5,,web-admin,b\n\
                     192.0.2.6,,ssh,root,c\n\
                     192.0.2.6,,ssh,root,c\n\
                     ,pve9,,root,d\n\
                     192.0.2.7,,,root,e\n\
                     192.0.2.7,,,root,f\n";
        let none = HashMap::new();
        let p = plan(&vault, &tree, rows(first), &none).unwrap();
        assert_eq!(
            text(&p),
            [
                "2 root None New 1 repeated",
                "3 web-admin None New 1 repeated",
                "4 root Some(Ssh) New 1",
                "6 root None New 1",
                "7 root None Conflict 0",
                "8 root None Conflict 0",
            ]
        );
        assert_eq!((p.covered, p.save.len(), p.missing.len()), (3, 4, 0));

        // The protocols picked in the preview are remembered by the list.
        let chosen = HashMap::from([
            (2, LoginProtocol::Ssh),
            (3, LoginProtocol::Web),
            (7, LoginProtocol::Ssh),
            (8, LoginProtocol::Web),
        ]);
        let p = plan(&vault, &tree, rows(first), &chosen).unwrap();
        assert!(p
            .items
            .iter()
            .all(|i| i.status == Status::New && !i.repeated));
        vault.update_device_logins(&p.save, &[]).unwrap();
        assert_eq!(vault.device_logins().unwrap().len(), 6);

        let second = "192.0.2.5,pve5,,root,a\n\
                      192.0.2.5,pve5,,web-admin,NEW\n\
                      192.0.2.6,name6,ssh,root,c\n\
                      192.0.2.7,,,root,e\n\
                      192.0.2.7,,,root,f\n\
                      192.0.2.8,,,root,g\n";
        let p = plan(&vault, &tree, rows(second), &none).unwrap();
        assert_eq!(
            text(&p),
            [
                "2 root Some(Ssh) Same 1",
                "3 web-admin Some(Web) Changed 0",
                "4 root Some(Ssh) Changed 1",
                "5 root Some(Ssh) Same 0",
                "6 root Some(Web) Same 0",
                "7 root None New 0",
            ]
        );
        let missing: Vec<_> = p.missing.iter().map(|e| e.address().to_string()).collect();
        assert_eq!(missing, ["pve9"]);
        // Only a changed password is written again.
        let passwords: Vec<_> = p.save.iter().map(|(_, p)| p.is_some()).collect();
        assert_eq!(passwords, [true, false, true]);
        vault.update_device_logins(&p.save, &[]).unwrap();
        let again = plan(&vault, &tree, rows(second), &none).unwrap();
        assert!(again.save.is_empty());
    }
}
