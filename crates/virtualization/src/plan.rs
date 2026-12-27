//! Comparison of an inventory with the connection tree, and the changes the
//! user has picked from it.
//!
//! Nothing is ever deleted: what the system no longer lists is only listed. A name
//! or address the user has changed by hand is left alone.

use std::collections::BTreeMap;

use rustremote_core::device_passwords::Address;
use rustremote_core::{
    Connection, ConnectionTree, Inheritable, NodeId, NodeKind, Protocol, Settings,
};
use serde::{Deserialize, Serialize};

use crate::common::{Inventory, Item, Kind};
use crate::datacenter::{Cluster, Problem};
use crate::error::{Result, VirtualError};

/// Where a connection of the tree came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    /// [`Inventory::cluster_id`].
    pub cluster: String,
    /// [`Item::key`].
    pub key: String,
    /// Its name there when it was imported.
    pub name: String,
    /// Address it had then; `None` when it was typed by hand.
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
    /// Clusters of a Datacenter Manager that are known under their own id too.
    pub aliases: BTreeMap<String, String>,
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
    /// In the tree; its name or address is another one there now.
    Changed,
}

/// An old and a new value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Update {
    /// Value in the tree.
    pub from: String,
    /// Value now.
    pub to: String,
}

/// A node or guest and how it stands to the tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Row {
    /// The node or guest.
    #[serde(flatten)]
    pub item: Item,
    /// Its cluster, when there is more than one.
    pub cluster: Option<String>,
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

/// An imported connection that is not listed any more.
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
    /// SSH or RDP, when not the one that fits its system.
    #[serde(default)]
    pub protocol: Option<Protocol>,
    /// Name in the tree, when not the one the system has.
    #[serde(default)]
    pub name: Option<String>,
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
    /// Give new connections the tags they have there.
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

/// What has changed since `link` was made, as far as the user has not.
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
            cluster: None,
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
            let server = matches!(item.kind, Kind::Node | Kind::Controller);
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

fn new_connection(item: &Item, host: String, protocol: Protocol) -> Connection {
    let mut settings = Settings {
        protocol: Inheritable::Value(protocol),
        ..Settings::default()
    };
    if item.management.is_some() {
        settings.management = Inheritable::Value(item.management.clone());
    }
    Connection {
        host,
        port: None,
        description: Some(item.description.clone()),
        settings,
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
    let failed = |err: rustremote_core::CoreError| VirtualError::Tree(err.to_string());
    let mut add = Vec::new();
    for wanted in &selection.add {
        let row = plan.rows.iter().find(|row| row.item.key == wanted.key);
        let fresh = |row: &&Row| !matches!(row.status, Status::Same | Status::Changed);
        if let Some(row) = row.filter(fresh) {
            let host = Address::parse(&wanted.host).ok_or(VirtualError::BadAddress)?;
            let protocol = match (wanted.protocol, row.item.windows) {
                (Some(Protocol::Rdp), _) | (None, true) => Protocol::Rdp,
                _ => Protocol::Ssh,
            };
            let own = wanted.name.as_deref().map(str::trim);
            let name = own.filter(|own| !own.is_empty()).unwrap_or(&row.item.name);
            add.push((&row.item, name, host.to_string(), protocol));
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
            _ => return Err(VirtualError::NoFolder),
        },
        Target::New(name) if !name.trim().is_empty() => {
            tree.add_folder(None, name.trim()).map_err(failed)?
        }
        Target::New(_) => return Err(VirtualError::NoFolder),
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
    for (item, name, host, protocol) in add {
        let parent = match (item.kind, guests) {
            (Kind::Node | Kind::Controller, _) => target,
            (_, Some(folder)) => folder,
            _ if guests_name.is_empty() => target,
            _ => {
                let folder = tree.add_folder(Some(target), guests_name).map_err(failed)?;
                guests = Some(folder);
                folder
            }
        };
        // With the name of the system: one chosen by the user is kept later on.
        let made = link(item, listed(item, &host));
        let id = tree
            .add_connection(Some(parent), name, new_connection(item, host, protocol))
            .map_err(failed)?;
        if let Some(node) = tree.get_mut(id) {
            node.icon = Some(item.icon.to_owned());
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

impl Links {
    /// Id to use for a cluster of a Datacenter Manager. One that was imported
    /// from the cluster itself is recognised, and the other way round.
    fn settle(&mut self, cluster: &Cluster) -> String {
        let (own, listed) = (&cluster.inventory.cluster_id, &cluster.listed_id);
        let id = if own != listed {
            own.clone()
        } else if let Some(known) = self.aliases.get(listed) {
            return known.clone();
        } else if let Some(found) = self.recognise(&cluster.inventory) {
            found
        } else {
            return listed.clone();
        };
        for link in self.hosts.values_mut().filter(|l| l.cluster == *listed) {
            link.cluster.clone_from(&id);
        }
        if let Some(folders) = self.folders.remove(listed) {
            self.folders.entry(id.clone()).or_insert(folders);
        }
        self.aliases.insert(listed.clone(), id.clone());
        id
    }

    /// The cluster most of whose hosts are in `inventory` with number and name.
    fn recognise(&self, inventory: &Inventory) -> Option<String> {
        let mut found: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
        for link in self.hosts.values() {
            // The keys of other systems never match.
            let same = |item: &&Item| item.key == link.key && item.name == link.name;
            let hit = inventory.items.iter().any(|item| same(&item));
            let count = found.entry(&link.cluster).or_default();
            *count = (count.0 + usize::from(hit), count.1 + 1);
        }
        let taken = |id: &str| self.aliases.values().any(|own| own == id) || id.starts_with("pdm:");
        found
            .into_iter()
            .filter(|(id, (hits, all))| *hits >= 2 && hits * 2 > *all && !taken(id))
            .max_by_key(|(_, (hits, _))| *hits)
            .map(|(id, _)| id.to_owned())
    }
}

/// Key of an item among those of several clusters.
fn joined(cluster: &Cluster, key: &str) -> String {
    format!("{}/{key}", cluster.name)
}

fn settled(links: &mut Links, cluster: &Cluster) -> Inventory {
    Inventory {
        cluster_id: links.settle(cluster),
        ..cluster.inventory.clone()
    }
}

/// [`compare`] for all clusters of a Datacenter Manager. The keys of the rows
/// begin with the name of the cluster.
pub fn compare_all(tree: &ConnectionTree, links: &Links, clusters: &[Cluster]) -> Plan {
    let mut links = links.clone();
    let mut all = Plan {
        rows: Vec::new(),
        gone: Vec::new(),
    };
    for cluster in clusters {
        let inventory = settled(&mut links, cluster);
        let plan = compare(tree, &links, &inventory);
        all.rows.extend(plan.rows.into_iter().map(|mut row| {
            row.item.key = joined(cluster, &row.item.key);
            row.cluster = Some(cluster.name.clone());
            row
        }));
        // Nothing can be said about a cluster that could not be read.
        if cluster.problem != Some(Problem::NotListed) {
            all.gone.extend(plan.gone);
        }
    }
    all
}

/// [`apply`] for the rows of [`compare_all`]. Every cluster gets a folder of its
/// own in the chosen one; one that was imported before keeps its folder.
/// `datacenter` is the id under which the chosen folder is remembered.
pub fn apply_all(
    tree: &mut ConnectionTree,
    links: &mut Links,
    datacenter: &str,
    clusters: &[Cluster],
    selection: &Selection,
) -> Result<Applied> {
    let failed = |err: rustremote_core::CoreError| VirtualError::Tree(err.to_string());
    let mut done = Applied::default();
    let mut top = None;
    for cluster in clusters {
        let inventory = settled(links, cluster);
        let prefix = joined(cluster, "");
        let own = |keys: &[String]| -> Vec<String> {
            let own = keys.iter().filter_map(|key| key.strip_prefix(&prefix));
            own.map(str::to_owned).collect()
        };
        let add: Vec<Add> = selection
            .add
            .iter()
            .filter_map(|add| {
                Some(Add {
                    key: add.key.strip_prefix(&prefix)?.to_owned(),
                    ..add.clone()
                })
            })
            .collect();
        let target = if add.is_empty() {
            // Not looked at.
            Target::New(String::new())
        } else if let Some(folder) = suggested_folder(tree, links, &inventory.cluster_id) {
            Target::Folder(folder)
        } else {
            let above = match (top, &selection.target) {
                (Some(id), _) => id,
                (None, Target::Folder(id)) if tree.get(*id).is_some_and(|n| n.is_folder()) => *id,
                (None, Target::New(name)) if !name.trim().is_empty() => {
                    tree.add_folder(None, name.trim()).map_err(failed)?
                }
                _ => return Err(VirtualError::NoFolder),
            };
            top = Some(above);
            let inside = tree.children(Some(above)).map_err(failed)?;
            let known = inside.iter().copied().find(|id| {
                let node = tree.get(*id);
                node.is_some_and(|node| node.is_folder() && node.name == cluster.name)
            });
            Target::Folder(match known {
                Some(id) => id,
                None => tree
                    .add_folder(Some(above), cluster.name.as_str())
                    .map_err(failed)?,
            })
        };
        let part = Selection {
            target,
            guests: selection.guests.clone(),
            add,
            rename: own(&selection.rename),
            readdress: own(&selection.readdress),
            tags: selection.tags,
        };
        let one = apply(tree, links, &inventory, &part)?;
        done.added += one.added;
        done.updated += one.updated;
    }
    if let Some(target) = top {
        let folders = Folders {
            target,
            guests: None,
        };
        links.folders.insert(datacenter.to_owned(), folders);
    }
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
            icon: "linux",
            description: format!("VM ({name})"),
            management: (kind == "node").then(|| "proxmox".into()),
            addresses: addresses.iter().map(|a| (*a).to_owned()).collect(),
            no_address: None,
            tags: vec!["prod".into()],
        }
    }

    fn inventory(items: Vec<Item>) -> Inventory {
        Inventory {
            cluster_id: "AA:BB".into(),
            name: "ankara".into(),
            items,
            templates: 0,
        }
    }

    fn pick(add: &[(&str, &str)]) -> Selection {
        let add = add.iter().map(|(key, host)| Add {
            key: (*key).into(),
            host: (*host).into(),
            protocol: None,
            name: None,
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
        assert_eq!(bad, Err(VirtualError::BadAddress));
        let mut nowhere = pick(&[("qemu/1", "10.0.0.1")]);
        nowhere.target = Target::Folder(NodeId::new());
        assert_eq!(
            apply(&mut tree, &mut links, &now, &nowhere),
            Err(VirtualError::NoFolder)
        );
        assert!(tree.is_empty() && links == Links::default());
    }

    fn cluster(name: &str, id: Option<&str>, items: Vec<Item>) -> Cluster {
        let listed_id = format!("pdm:10.0.0.250:8443/{name}");
        Cluster {
            name: name.into(),
            inventory: Inventory {
                cluster_id: id.map_or(listed_id.clone(), str::to_owned),
                ..inventory(items)
            },
            listed_id,
            endpoints: Vec::new(),
            problem: id.is_none().then_some(Problem::NoLogin),
        }
    }

    fn all_of(clusters: &[(&str, &str, &str)]) -> Selection {
        Selection {
            target: Target::New("Datacenter".into()),
            guests: "VMs".into(),
            add: clusters
                .iter()
                .map(|(cluster, key, host)| Add {
                    key: format!("{cluster}/{key}"),
                    host: (*host).into(),
                    protocol: None,
                    name: None,
                })
                .collect(),
            rename: Vec::new(),
            readdress: Vec::new(),
            tags: false,
        }
    }

    #[test]
    fn clusters_keep_apart_what_has_the_same_number() {
        let (mut tree, mut links) = (ConnectionTree::new(), Links::default());
        let clusters = [
            cluster("a", None, vec![item("qemu/101", "web", &["10.0.1.1"])]),
            cluster("b", None, vec![item("qemu/101", "db", &["10.0.2.1"])]),
        ];
        let picked = all_of(&[("a", "qemu/101", "10.0.1.1"), ("b", "qemu/101", "10.0.2.1")]);
        let done = apply_all(&mut tree, &mut links, "pdm:x", &clusters, &picked).unwrap();
        assert_eq!(done.added, 2);
        let plan = compare_all(&tree, &links, &clusters);
        let brief: Vec<_> = plan
            .rows
            .iter()
            .map(|r| (r.item.key.as_str(), r.status, r.path.as_deref().unwrap()))
            .collect();
        assert_eq!(
            brief,
            [
                ("a/qemu/101", Status::Same, "Datacenter / a / VMs / web"),
                ("b/qemu/101", Status::Same, "Datacenter / b / VMs / db")
            ]
        );
        assert!(suggested_folder(&tree, &links, "pdm:x").is_some());
        // A cluster that cannot be read now has lost nothing.
        let mut lost = cluster("a", None, Vec::new());
        assert_eq!(compare_all(&tree, &links, &[lost.clone()]).gone.len(), 1);
        lost.problem = Some(Problem::NotListed);
        assert!(compare_all(&tree, &links, &[lost]).gone.is_empty());
    }

    #[test]
    fn a_cluster_is_the_same_one_with_and_without_the_datacenter_manager() {
        let items = || {
            vec![
                item("node/pve1", "pve1", &["10.0.1.9"]),
                item("qemu/101", "web", &["10.0.1.1"]),
                item("qemu/102", "db", &["10.0.1.2"]),
            ]
        };
        let bare = || {
            let mut items = items();
            items.iter_mut().for_each(|item| item.addresses.clear());
            items
        };
        // First from the cluster itself.
        let (mut tree, mut links) = (ConnectionTree::new(), Links::default());
        let own = inventory(items());
        let mut first = all_of(&[]);
        first.add = ["node/pve1", "qemu/101", "qemu/102"]
            .iter()
            .zip(["10.0.1.9", "10.0.1.1", "10.0.1.2"])
            .map(|(key, host)| Add {
                key: (*key).into(),
                host: host.into(),
                protocol: None,
                name: None,
            })
            .collect();
        apply(&mut tree, &mut links, &own, &first).unwrap();
        let mut more = bare();
        more.push(item("qemu/103", "new", &["10.0.1.3"]));
        let listed = [cluster("a", None, more)];
        let plan = compare_all(&tree, &links, &listed);
        let states: Vec<_> = plan.rows.iter().map(|r| r.status).collect();
        assert_eq!(
            states,
            [Status::Same, Status::Same, Status::Same, Status::New]
        );
        // The new one goes to the others.
        let picked = all_of(&[("a", "qemu/103", "10.0.1.3")]);
        apply_all(&mut tree, &mut links, "pdm:x", &listed, &picked).unwrap();
        let id = compare_all(&tree, &links, &listed).rows[3].path.clone();
        assert_eq!(id.as_deref(), Some("Datacenter / VMs / new"));

        // First from the Datacenter Manager, then with a login for the cluster.
        let (mut tree, mut links) = (ConnectionTree::new(), Links::default());
        let picked = all_of(&[("a", "qemu/101", "10.0.1.50")]);
        let listed = [cluster("a", None, bare())];
        apply_all(&mut tree, &mut links, "pdm:x", &listed, &picked).unwrap();
        let read = [cluster("a", Some("AA:BB"), items())];
        let row = &compare_all(&tree, &links, &read).rows[1];
        // Its address was typed by hand and is left alone.
        assert_eq!((row.status, row.readdress.is_none()), (Status::Same, true));
        apply_all(&mut tree, &mut links, "pdm:x", &read, &all_of(&[])).unwrap();
        assert!(links.hosts.values().all(|link| link.cluster == "AA:BB"));
        assert_eq!(
            compare(&tree, &links, &inventory(items())).rows[1].status,
            Status::Same
        );
    }

    #[test]
    fn a_name_given_while_importing_stays() {
        let (mut tree, mut links) = (ConnectionTree::new(), Links::default());
        let read = |name: &str| {
            inventory(vec![
                item("qemu/101", name, &["192.0.2.1"]),
                item("qemu/102", "db", &["192.0.2.2"]),
            ])
        };
        let mut picked = all_of(&[]);
        let add = |key: &str, host: &str, name: &str| Add {
            key: key.into(),
            host: host.into(),
            protocol: None,
            name: Some(name.into()),
        };
        picked.add = vec![
            add("qemu/101", "192.0.2.1", " Shop "),
            add("qemu/102", "192.0.2.2", "  "),
        ];
        apply(&mut tree, &mut links, &read("web"), &picked).unwrap();
        let mut names: Vec<_> = tree
            .nodes()
            .filter(|node| !node.is_folder())
            .map(|node| node.name.clone())
            .collect();
        names.sort();
        assert_eq!(names, ["Shop", "db"]);
        // Known by its number, also after a new name on the other side.
        for name in ["web", "web-2"] {
            let row = &compare(&tree, &links, &read(name)).rows[0];
            assert_eq!((row.status, row.rename.is_none()), (Status::Same, true));
        }
    }
}
