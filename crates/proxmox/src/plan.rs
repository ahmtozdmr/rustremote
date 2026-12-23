//! Comparison of an inventory with the connection tree, and the changes the
//! user has picked from it.
//!
//! Nothing is ever deleted: what is no longer in Proxmox is only listed. A name
//! or address the user has changed by hand is left alone.

use std::collections::BTreeMap;

use rustremote_core::device_passwords::Address;
use rustremote_core::{
    Connection, ConnectionTree, Inheritable, NodeId, NodeKind, Protocol, Settings,
};
use serde::{Deserialize, Serialize};

use crate::client::DEFAULT_PORT;
use crate::error::{ProxmoxError, Result};
use crate::inventory::{Inventory, Item, Kind};

/// Where a connection of the tree came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    /// [`Inventory::cluster_id`].
    pub cluster: String,
    /// [`Item::key`].
    pub key: String,
    /// Name in Proxmox when it was imported.
    pub name: String,
    /// Address Proxmox gave then; `None` when it was typed by hand.
    #[serde(default)]
    pub host: Option<String>,
}

/// Folders an import went into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folders {
    /// Chosen folder, with the nodes.
    pub target: NodeId,
    /// Folder of the guests in it.
    #[serde(default)]
    pub guests: Option<NodeId>,
}

/// What earlier imports made, kept next to the tree.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Links {
    /// By connection. One that is gone from the tree was deleted by the user
    /// and is not offered as new.
    pub hosts: BTreeMap<NodeId, Link>,
    /// By cluster.
    pub folders: BTreeMap<String, Folders>,
}

/// How a row stands to the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Not in the tree.
    New,
    /// Imported before and deleted from the tree since.
    Deleted,
    /// Another connection has this address.
    Exists,
    /// In the tree and up to date.
    Same,
    /// In the tree; its name or address is another one in Proxmox now.
    Changed,
}

/// An old and a new value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Update {
    /// Value in the tree.
    pub from: String,
    /// Value in Proxmox.
    pub to: String,
}

/// A node or guest and how it stands to the tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Row {
    /// The node or guest.
    #[serde(flatten)]
    pub item: Item,
    /// See [`Status`].
    pub status: Status,
    /// Connection in the tree.
    pub id: Option<NodeId>,
    /// Folders and name of that connection.
    pub path: Option<String>,
    /// Another name.
    pub rename: Option<Update>,
    /// Another address.
    pub readdress: Option<Update>,
}

/// An imported connection that Proxmox does not list any more.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Gone {
    /// Connection in the tree.
    pub id: NodeId,
    /// Its folders and name.
    pub path: String,
}

/// Outcome of [`compare`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Plan {
    /// Every node and guest.
    pub rows: Vec<Row>,
    /// Imported before, not seen now: deleted, or hidden from this login.
    pub gone: Vec<Gone>,
}

/// One node or guest to add.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Add {
    /// [`Item::key`].
    pub key: String,
    /// Address, one of the item's or typed by hand.
    pub host: String,
}

/// Where new connections go.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    /// An existing folder.
    Folder(NodeId),
    /// A new folder at the top of the tree.
    New(String),
}

/// What the user has picked.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Selection {
    /// Folder of the nodes.
    pub target: Target,
    /// Name of the folder for the guests in it.
    pub guests: String,
    /// New connections.
    pub add: Vec<Add>,
    /// Keys whose new name is taken over.
    pub rename: Vec<String>,
    /// Keys whose new address is taken over.
    pub readdress: Vec<String>,
    /// Give new connections the tags they have in Proxmox.
    pub tags: bool,
}

/// What [`apply`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Applied {
    /// New connections.
    pub added: usize,
    /// Connections with a new name or address.
    pub updated: usize,
}

fn path(tree: &ConnectionTree, id: NodeId) -> String {
    let above = tree.ancestors(id).unwrap_or_default();
    let names: Vec<&str> = above
        .into_iter()
        .chain([id])
        .filter_map(|id| Some(tree.get(id)?.name.as_str()))
        .collect();
    names.join(" / ")
}

fn connection(tree: &ConnectionTree, id: NodeId) -> Option<&Connection> {
    match &tree.get(id)?.kind {
        NodeKind::Connection(connection) => Some(connection),
        NodeKind::Folder(_) => None,
    }
}

fn same_address(a: &str, b: &str) -> bool {
    Address::parse(a).is_some_and(|a| Address::parse(b) == Some(a))
}

/// What Proxmox changed since `link` was made, as far as the user has not.
fn updates(tree: &ConnectionTree, id: NodeId, link: &Link, item: &Item) -> [Option<Update>; 2] {
    let (Some(node), Some(own)) = (tree.get(id), connection(tree, id)) else {
        return [None, None];
    };
    let rename = (node.name == link.name && item.name != link.name).then(|| Update {
        from: link.name.clone(),
        to: item.name.clone(),
    });
    let known = link
        .host
        .as_deref()
        .filter(|host| same_address(host, &own.host));
    let readdress = known.and_then(|host| {
        // One of several addresses may have been picked: it still counts.
        let still = item.addresses.iter().any(|a| same_address(a, host));
        let to = item.addresses.first().filter(|_| !still)?;
        Some(Update {
            from: own.host.clone(),
            to: to.clone(),
        })
    });
    [rename, readdress]
}

/// Compare `inventory` with the tree. Changes nothing.
pub fn compare(tree: &ConnectionTree, links: &Links, inventory: &Inventory) -> Plan {
    let mut linked: BTreeMap<&str, (NodeId, &Link)> = BTreeMap::new();
    let mut deleted: Vec<&str> = Vec::new();
    for (id, link) in &links.hosts {
        if link.cluster != inventory.cluster_id {
            continue;
        }
        if connection(tree, *id).is_some() {
            linked.insert(&link.key, (*id, link));
        } else {
            deleted.push(&link.key);
        }
    }
    let mut by_address: BTreeMap<Address, Vec<NodeId>> = BTreeMap::new();
    for node in tree.nodes() {
        let NodeKind::Connection(own) = &node.kind else {
            continue;
        };
        let web = tree
            .resolve_settings(node.id)
            .is_ok_and(|settings| settings.protocol == Protocol::Web);
        if let Some(address) = Address::parse(&own.host).filter(|_| !web) {
            by_address.entry(address).or_default().push(node.id);
        }
    }
    let rows = inventory.items.iter().map(|item| {
        let mut row = Row {
            item: item.clone(),
            status: Status::New,
            id: None,
            path: None,
            rename: None,
            readdress: None,
        };
        if let Some((id, link)) = linked.get(item.key.as_str()) {
            [row.rename, row.readdress] = updates(tree, *id, link, item);
            row.status = match (&row.rename, &row.readdress) {
                (None, None) => Status::Same,
                _ => Status::Changed,
            };
            row.id = Some(*id);
        } else {
            let same: Vec<NodeId> = item
                .addresses
                .iter()
                .filter_map(|address| by_address.get(&Address::parse(address)?))
                .flatten()
                .copied()
                .collect();
            let named = |id: &&NodeId| {
                tree.get(**id)
                    .is_some_and(|node| node.name.to_lowercase() == item.name.to_lowercase())
            };
            // A guest behind NAT may share its address with another machine, so
            // its name counts too. A server does not.
            let server = item.kind == Kind::Node;
            let own = same.iter().find(named);
            if let Some(id) = own.or(same.first().filter(|_| server)) {
                (row.status, row.id) = (Status::Same, Some(*id));
            } else if let Some(id) = same.first() {
                (row.status, row.id) = (Status::Exists, Some(*id));
            } else if deleted.contains(&item.key.as_str()) {
                row.status = Status::Deleted;
            }
        }
        row.path = row.id.map(|id| path(tree, id));
        row
    });
    let rows = rows.collect();
    let gone = linked
        .iter()
        .filter(|(key, _)| !inventory.items.iter().any(|item| item.key == **key))
        .map(|(_, (id, _))| Gone {
            id: *id,
            path: path(tree, *id),
        })
        .collect();
    Plan { rows, gone }
}

/// Folder the last import of this cluster went into, if it still exists.
pub fn suggested_folder(tree: &ConnectionTree, links: &Links, cluster: &str) -> Option<NodeId> {
    let folder = links.folders.get(cluster)?.target;
    tree.get(folder)
        .filter(|node| node.is_folder())
        .map(|_| folder)
}

fn icon(item: &Item) -> &'static str {
    match item.kind {
        Kind::Node => "proxmox",
        _ if item.windows => "windows",
        _ if item.os == "debian" => "debian",
        _ if item.os == "ubuntu" => "ubuntu",
        _ => "linux",
    }
}

fn new_connection(inventory: &Inventory, item: &Item, host: String) -> Connection {
    let protocol = if item.windows {
        Protocol::Rdp
    } else {
        Protocol::Ssh
    };
    let mut settings = Settings {
        protocol: Inheritable::Value(protocol),
        ..Settings::default()
    };
    let what = match (item.kind, item.vmid) {
        (Kind::Vm, Some(id)) => format!("VM {id}"),
        (Kind::Container, Some(id)) => format!("CT {id}"),
        _ => {
            settings.management = Inheritable::Value(Some(match inventory.port {
                DEFAULT_PORT => "proxmox".to_owned(),
                port => format!("https://{}:{port}/", bracketed(&host)),
            }));
            "VE".to_owned()
        }
    };
    Connection {
        host,
        port: None,
        description: Some(format!("Proxmox {what} ({})", inventory.name)),
        settings,
    }
}

fn bracketed(host: &str) -> String {
    match host.contains(':') {
        true => format!("[{host}]"),
        false => host.to_owned(),
    }
}

/// Make the picked changes in `tree` and `links`. Everything is compared again
/// first, so a selection made on an older tree does no harm.
pub fn apply(
    tree: &mut ConnectionTree,
    links: &mut Links,
    inventory: &Inventory,
    selection: &Selection,
) -> Result<Applied> {
    let plan = compare(tree, links, inventory);
    let failed = |err: rustremote_core::CoreError| ProxmoxError::Tree(err.to_string());
    let mut add = Vec::new();
    for wanted in &selection.add {
        let row = plan.rows.iter().find(|row| row.item.key == wanted.key);
        let fresh = |row: &&Row| !matches!(row.status, Status::Same | Status::Changed);
        if let Some(row) = row.filter(fresh) {
            let host = Address::parse(&wanted.host).ok_or(ProxmoxError::BadAddress)?;
            add.push((&row.item, host.to_string()));
        }
    }
    let link = |item: &Item, host: Option<String>| Link {
        cluster: inventory.cluster_id.clone(),
        key: item.key.clone(),
        name: item.name.clone(),
        host,
    };
    let listed = |item: &Item, host: &str| {
        let known = item.addresses.iter().any(|a| same_address(a, host));
        known.then(|| host.to_owned())
    };
    let mut done = Applied::default();
    for row in &plan.rows {
        let (Some(id), Status::Same | Status::Changed) = (row.id, row.status) else {
            continue;
        };
        if let Some(own) = connection(tree, id).filter(|_| !links.hosts.contains_key(&id)) {
            // Added by hand before: followed from now on.
            let host = listed(&row.item, &own.host);
            links.hosts.insert(id, link(&row.item, host));
        }
        let rename = row
            .rename
            .as_ref()
            .filter(|_| selection.rename.contains(&row.item.key));
        let readdress = row
            .readdress
            .as_ref()
            .filter(|_| selection.readdress.contains(&row.item.key));
        let (Some(node), Some(known)) = (tree.get_mut(id), links.hosts.get_mut(&id)) else {
            continue;
        };
        if let Some(update) = rename {
            node.name.clone_from(&update.to);
            known.name.clone_from(&update.to);
        }
        if let (Some(update), NodeKind::Connection(own)) = (readdress, &mut node.kind) {
            own.host.clone_from(&update.to);
            known.host = Some(update.to.clone());
        }
        done.updated += usize::from(rename.is_some() || readdress.is_some());
    }
    if add.is_empty() {
        return Ok(done);
    }

    let target = match &selection.target {
        Target::Folder(id) => match tree.get(*id) {
            Some(node) if node.is_folder() => *id,
            _ => return Err(ProxmoxError::NoFolder),
        },
        Target::New(name) if !name.trim().is_empty() => {
            tree.add_folder(None, name.trim()).map_err(failed)?
        }
        Target::New(_) => return Err(ProxmoxError::NoFolder),
    };
    let known = links.folders.get(&inventory.cluster_id).copied();
    let guests_name = selection.guests.trim();
    let inside = tree.children(Some(target)).map_err(failed)?;
    let mut guests = inside.iter().copied().find(|id| {
        tree.get(*id).is_some_and(|node| {
            node.is_folder()
                && (known.and_then(|known| known.guests) == Some(*id) || node.name == guests_name)
        })
    });
    for (item, host) in add {
        let parent = match (item.kind, guests) {
            (Kind::Node, _) => target,
            (_, Some(folder)) => folder,
            _ if guests_name.is_empty() => target,
            _ => {
                let folder = tree.add_folder(Some(target), guests_name).map_err(failed)?;
                guests = Some(folder);
                folder
            }
        };
        let made = link(item, listed(item, &host));
        let id = tree
            .add_connection(
                Some(parent),
                item.name.as_str(),
                new_connection(inventory, item, host),
            )
            .map_err(failed)?;
        if let Some(node) = tree.get_mut(id) {
            node.icon = Some(icon(item).to_owned());
        }
        if selection.tags {
            tree.set_tags(id, &item.tags).map_err(failed)?;
        }
        // Forget the deleted one it replaces.
        links.hosts.retain(|id, old| {
            (&old.cluster, &old.key) != (&made.cluster, &made.key) || tree.get(*id).is_some()
        });
        links.hosts.insert(id, made);
        done.added += 1;
    }
    links
        .folders
        .insert(inventory.cluster_id.clone(), Folders { target, guests });
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(key: &str, name: &str, addresses: &[&str]) -> Item {
        let (kind, id) = key.split_once('/').unwrap();
        Item {
            key: key.into(),
            kind: match kind {
                "node" => Kind::Node,
                "qemu" => Kind::Vm,
                _ => Kind::Container,
            },
            name: name.into(),
            node: "pve1".into(),
            vmid: id.parse().ok(),
            running: true,
            windows: name.starts_with("win"),
            os: String::new(),
            addresses: addresses.iter().map(|a| (*a).to_owned()).collect(),
            no_address: None,
            tags: vec!["prod".into()],
        }
    }

    fn inventory(items: Vec<Item>) -> Inventory {
        Inventory {
            cluster_id: "AA:BB".into(),
            name: "ankara".into(),
            port: 8006,
            items,
            templates: 0,
        }
    }

    fn pick(add: &[(&str, &str)]) -> Selection {
        let add = add.iter().map(|(key, host)| Add {
            key: (*key).into(),
            host: (*host).into(),
        });
        Selection {
            target: Target::New("ankara".into()),
            guests: "Guests".into(),
            add: add.collect(),
            rename: Vec::new(),
            readdress: Vec::new(),
            tags: true,
        }
    }

    fn statuses(plan: &Plan) -> Vec<Status> {
        plan.rows.iter().map(|row| row.status).collect()
    }

    #[test]
    fn import_then_follow_changes() {
        let (mut tree, mut links) = (ConnectionTree::new(), Links::default());
        let first = inventory(vec![
            item("node/pve1", "pve1", &["10.0.0.1"]),
            item("qemu/101", "web", &["10.0.0.11", "172.16.0.11"]),
            item("qemu/102", "win-dc", &[]),
        ]);
        assert_eq!(statuses(&compare(&tree, &links, &first)), [Status::New; 3]);
        let all = pick(&[
            ("node/pve1", "10.0.0.1"),
            ("qemu/101", "172.16.0.11"),
            ("qemu/102", " 10.0.0.12 "),
        ]);
        assert_eq!(apply(&mut tree, &mut links, &first, &all).unwrap().added, 3);
        let find =
            |tree: &ConnectionTree, name: &str| tree.nodes().find(|n| n.name == name).unwrap().id;
        let (pve, web, win) = (
            find(&tree, "pve1"),
            find(&tree, "web"),
            find(&tree, "win-dc"),
        );
        assert_eq!(path(&tree, pve), "ankara / pve1");
        assert_eq!(path(&tree, web), "ankara / Guests / web");
        assert_eq!(
            tree.resolve_settings(pve).unwrap().management.as_deref(),
            Some("proxmox")
        );
        assert_eq!(tree.resolve_settings(win).unwrap().protocol, Protocol::Rdp);
        assert_eq!(tree.get(win).unwrap().tags, ["prod"]);
        assert_eq!(connection(&tree, win).unwrap().host, "10.0.0.12");
        // The same selection again adds nothing.
        assert_eq!(statuses(&compare(&tree, &links, &first)), [Status::Same; 3]);
        assert_eq!(
            apply(&mut tree, &mut links, &first, &all).unwrap(),
            Applied::default()
        );

        // The picked second address is gone, 102 has another one than the typed.
        let second = inventory(vec![
            item("node/pve1", "pve1", &["10.0.0.1"]),
            item("qemu/101", "web-new", &["10.0.0.99"]),
            item("qemu/102", "win-dc", &["10.0.0.55"]),
        ]);
        let plan = compare(&tree, &links, &second);
        assert_eq!(
            statuses(&plan),
            [Status::Same, Status::Changed, Status::Same]
        );
        let mut only_name = pick(&[]);
        only_name.rename = vec!["qemu/101".into(), "qemu/102".into()];
        assert_eq!(
            apply(&mut tree, &mut links, &second, &only_name)
                .unwrap()
                .updated,
            1
        );
        assert_eq!(tree.get(web).unwrap().name, "web-new");
        assert_eq!(connection(&tree, web).unwrap().host, "172.16.0.11");
        let mut address = pick(&[]);
        address.readdress = vec!["qemu/101".into()];
        apply(&mut tree, &mut links, &second, &address).unwrap();
        assert_eq!(connection(&tree, web).unwrap().host, "10.0.0.99");
        assert_eq!(
            statuses(&compare(&tree, &links, &second)),
            [Status::Same; 3]
        );

        // Renamed by hand: Proxmox's name is not offered any more.
        tree.rename(web, "my web").unwrap();
        assert_eq!(compare(&tree, &links, &first).rows[1].rename, None);
    }

    #[test]
    fn missing_ones_stay_and_deleted_ones_are_not_new() {
        let (mut tree, mut links) = (ConnectionTree::new(), Links::default());
        let full = inventory(vec![
            item("qemu/1", "a", &["10.0.0.1"]),
            item("qemu/2", "b", &["10.0.0.2"]),
        ]);
        apply(
            &mut tree,
            &mut links,
            &full,
            &pick(&[("qemu/1", "10.0.0.1"), ("qemu/2", "10.0.0.2")]),
        )
        .unwrap();
        let plan = compare(&tree, &links, &inventory(vec![item("qemu/1", "a", &[])]));
        assert_eq!(plan.gone.len(), 1);
        assert_eq!(plan.gone[0].path, "ankara / Guests / b");
        assert_eq!(statuses(&plan), [Status::Same]);

        let id = links
            .hosts
            .iter()
            .find(|(_, l)| l.key == "qemu/1")
            .map(|(id, _)| *id)
            .unwrap();
        tree.remove(id).unwrap();
        assert_eq!(
            statuses(&compare(&tree, &links, &full)),
            [Status::Deleted, Status::Same]
        );
        let folder = suggested_folder(&tree, &links, "AA:BB").unwrap();
        let mut again = pick(&[("qemu/1", "10.0.0.1")]);
        again.target = Target::Folder(folder);
        again.guests = "Other language".into();
        apply(&mut tree, &mut links, &full, &again).unwrap();
        // Back in the folder of the first import, and the old link is gone.
        let plan = compare(&tree, &links, &full);
        assert_eq!(plan.rows[0].path.as_deref(), Some("ankara / Guests / a"));
        assert_eq!(links.hosts.len(), 2);
    }

    #[test]
    fn hosts_added_by_hand_are_recognised() {
        let (mut tree, mut links) = (ConnectionTree::new(), Links::default());
        let mut host = |name: &str, host: &str, protocol| {
            let settings = Settings {
                protocol: Inheritable::Value(protocol),
                ..Settings::default()
            };
            let connection = Connection {
                host: host.into(),
                settings,
                ..Connection::default()
            };
            tree.add_connection(None, name, connection).unwrap()
        };
        let web = host("WEB", "10.0.0.1", Protocol::Ssh);
        host("other", "10.0.0.2", Protocol::Ssh);
        host("Ankara 1", "10.0.0.4", Protocol::Ssh);
        host("c", "https://10.0.0.3:8006", Protocol::Web);
        let now = inventory(vec![
            item("qemu/1", "web", &["10.0.0.1"]),
            item("qemu/2", "b", &["10.0.0.2"]),
            item("qemu/3", "c", &["10.0.0.3"]),
            item("node/pve1", "pve1", &["10.0.0.4"]),
        ]);
        assert_eq!(
            statuses(&compare(&tree, &links, &now)),
            [Status::Same, Status::Exists, Status::New, Status::Same]
        );
        // The user may add the second one anyway; the first is followed.
        apply(
            &mut tree,
            &mut links,
            &now,
            &pick(&[("qemu/2", "10.0.0.2")]),
        )
        .unwrap();
        assert_eq!(tree.len(), 7);
        assert_eq!(links.hosts[&web].name, "web");
        let moved = inventory(vec![item("qemu/1", "web", &["10.0.0.9"])]);
        let row = compare(&tree, &links, &moved).rows.remove(0);
        assert!(row.readdress.is_some() && row.rename.is_none());
    }

    #[test]
    fn a_bad_selection_changes_nothing() {
        let (mut tree, mut links) = (ConnectionTree::new(), Links::default());
        let now = inventory(vec![item("qemu/1", "a", &[])]);
        let bad = apply(&mut tree, &mut links, &now, &pick(&[("qemu/1", "10.0.0")]));
        assert_eq!(bad, Err(ProxmoxError::BadAddress));
        let mut nowhere = pick(&[("qemu/1", "10.0.0.1")]);
        nowhere.target = Target::Folder(NodeId::new());
        assert_eq!(
            apply(&mut tree, &mut links, &now, &nowhere),
            Err(ProxmoxError::NoFolder)
        );
        assert!(tree.is_empty() && links == Links::default());
    }
}
