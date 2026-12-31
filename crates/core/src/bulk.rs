//! One change made to several hosts at once.
//!
//! A selected folder stands for the hosts in it: values are written to the
//! hosts, never to the folder. Only the listed fields change. Passwords are
//! left out on purpose: [`BulkField`] has no way to name one.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};
use crate::id::NodeId;
use crate::inherit::Inheritable;
use crate::protocol::Protocol;
use crate::settings::Settings;
use crate::tags::{has_tag, tag_key};
use crate::tree::{ConnectionTree, Node, NodeKind};

/// A setting that can be changed on several hosts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[allow(missing_docs)] // The names are those of the fields of `Settings`.
pub enum BulkField {
    Protocol,
    Username,
    Domain,
    Panel,
    Color,
    SshAuth,
    AutoOpenSftp,
    SftpAccess,
    RdpMode,
    RdpResolution,
    RdpNoNla,
    RdpNoSound,
    RdpNoClipboard,
    VncViewOnly,
    VncNoClipboard,
    WebEngine,
    WebIgnoreCertErrors,
    WebAutoLogin,
    Management,
    DeviceKind,
    Jump,
    SshAlgorithms,
    SerialLine,
}

impl BulkField {
    /// Whether the field means anything on a host with this protocol. Other
    /// hosts of the selection keep what they have.
    fn fits(self, protocol: Protocol) -> bool {
        use Protocol::{Rdp, Serial, Sftp, Ssh, Vnc, Web};
        match self {
            Self::Protocol | Self::Panel | Self::Color => true,
            Self::Username | Self::Jump => protocol != Serial,
            Self::SerialLine => protocol == Serial,
            Self::Domain
            | Self::RdpMode
            | Self::RdpResolution
            | Self::RdpNoNla
            | Self::RdpNoSound
            | Self::RdpNoClipboard => protocol == Rdp,
            Self::SshAuth
            | Self::AutoOpenSftp
            | Self::Management
            | Self::DeviceKind
            | Self::SshAlgorithms => {
                matches!(protocol, Ssh | Sftp)
            }
            Self::SftpAccess => protocol == Ssh,
            Self::VncViewOnly | Self::VncNoClipboard => protocol == Vnc,
            Self::WebEngine | Self::WebIgnoreCertErrors | Self::WebAutoLogin => protocol == Web,
        }
    }

    /// Copy this field; `true` when that changed something.
    fn copy(self, from: &Settings, to: &mut Settings) -> bool {
        fn set<T: Clone + PartialEq>(from: &T, to: &mut T) -> bool {
            let differs = from != to;
            if differs {
                *to = from.clone();
            }
            differs
        }
        match self {
            Self::Protocol => set(&from.protocol, &mut to.protocol),
            Self::Username => set(&from.username, &mut to.username),
            Self::Domain => set(&from.domain, &mut to.domain),
            Self::Panel => set(&from.panel, &mut to.panel),
            Self::Color => set(&from.color, &mut to.color),
            Self::SshAuth => set(&from.ssh_auth, &mut to.ssh_auth),
            Self::AutoOpenSftp => set(&from.auto_open_sftp, &mut to.auto_open_sftp),
            Self::SftpAccess => set(&from.sftp_access, &mut to.sftp_access),
            Self::RdpMode => set(&from.rdp_mode, &mut to.rdp_mode),
            Self::RdpResolution => set(&from.rdp_resolution, &mut to.rdp_resolution),
            Self::RdpNoNla => set(&from.rdp_no_nla, &mut to.rdp_no_nla),
            Self::RdpNoSound => set(&from.rdp_no_sound, &mut to.rdp_no_sound),
            Self::RdpNoClipboard => set(&from.rdp_no_clipboard, &mut to.rdp_no_clipboard),
            Self::VncViewOnly => set(&from.vnc_view_only, &mut to.vnc_view_only),
            Self::VncNoClipboard => set(&from.vnc_no_clipboard, &mut to.vnc_no_clipboard),
            Self::WebEngine => set(&from.web_engine, &mut to.web_engine),
            Self::WebIgnoreCertErrors => {
                set(&from.web_ignore_cert_errors, &mut to.web_ignore_cert_errors)
            }
            Self::WebAutoLogin => set(&from.web_auto_login, &mut to.web_auto_login),
            Self::Management => set(&from.management, &mut to.management),
            Self::DeviceKind => set(&from.device_kind, &mut to.device_kind),
            Self::Jump => set(&from.jump, &mut to.jump),
            Self::SshAlgorithms => set(&from.ssh_algorithms, &mut to.ssh_algorithms),
            Self::SerialLine => set(&from.serial_line, &mut to.serial_line),
        }
    }

    /// Whether both layers hold the same value.
    fn same(self, a: &Settings, b: &Settings) -> bool {
        !self.copy(a, &mut b.clone())
    }
}

/// New icon of the hosts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IconChange {
    /// Icon name; `None` = the protocol's icon.
    pub name: Option<String>,
}

/// New port of the hosts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortChange {
    /// `None` = the protocol's port.
    pub port: Option<u16>,
}

/// New place of the selected nodes; folders move with everything in them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoveTo {
    /// Target folder; `None` = top level.
    pub parent: Option<NodeId>,
    /// Gap in the target's present list of children; `None` appends.
    #[serde(default)]
    pub index: Option<usize>,
}

/// What to change. Everything left out stays as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BulkChange {
    /// The settings to change.
    pub fields: Vec<BulkField>,
    /// Values of `fields`; all others in here are ignored.
    pub settings: Settings,
    /// New icon.
    pub icon: Option<IconChange>,
    /// New port.
    pub port: Option<PortChange>,
    /// New place.
    pub move_to: Option<MoveTo>,
    /// Tags to add to the hosts.
    pub add_tags: Vec<String>,
    /// Tags to take off the hosts; those of a folder stay.
    pub remove_tags: Vec<String>,
}

/// What a change did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BulkOutcome {
    /// Hosts in the selection, those in selected folders included.
    pub hosts: Vec<NodeId>,
    /// Hosts that got a new value, in the order of the tree.
    pub changed: Vec<NodeId>,
    /// Nodes that moved.
    pub moved: usize,
    /// How many hosts each setting changed on.
    pub fields: Vec<(BulkField, usize)>,
    /// How many hosts got a new icon.
    pub icons: usize,
    /// How many hosts got a new port.
    pub ports: usize,
    /// How many hosts got or lost a tag.
    pub tags: usize,
    /// Hosts whose user name changed while they keep a password of their own.
    pub own_passwords: usize,
    /// Takes the change back.
    pub undo: BulkUndo,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Before {
    id: NodeId,
    settings: Settings,
    icon: Option<String>,
    port: Option<u16>,
    /// Tags it got, and those it lost.
    tags: (Vec<String>, Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Place {
    id: NodeId,
    parent: Option<NodeId>,
    index: usize,
}

/// Takes a [`BulkChange`] back. What was edited again since then stays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BulkUndo {
    change: BulkChange,
    hosts: Vec<Before>,
    places: Vec<Place>,
}

/// The selected nodes that are not inside another selected folder, and all
/// hosts of the selection, both in the order of the tree.
fn selection(tree: &ConnectionTree, ids: &[NodeId]) -> Result<(Vec<NodeId>, Vec<NodeId>)> {
    if let Some(unknown) = ids.iter().find(|id| tree.get(**id).is_none()) {
        return Err(CoreError::NodeNotFound(*unknown));
    }
    let wanted: BTreeSet<NodeId> = ids.iter().copied().collect();
    let (mut top, mut hosts) = (Vec::new(), Vec::new());
    let mut stack: Vec<(NodeId, bool)> = tree.roots().iter().rev().map(|id| (*id, false)).collect();
    while let Some((id, inside)) = stack.pop() {
        let picked = inside || wanted.contains(&id);
        if picked && !inside {
            top.push(id);
        }
        match tree.get(id).map(|node| &node.kind) {
            Some(NodeKind::Folder(folder)) => {
                stack.extend(folder.children.iter().rev().map(|child| (*child, picked)));
            }
            Some(NodeKind::Connection(_)) if picked => hosts.push(id),
            _ => {}
        }
    }
    Ok((top, hosts))
}

fn position(tree: &ConnectionTree, parent: Option<NodeId>, id: NodeId) -> Option<usize> {
    let siblings = tree.children(parent).ok()?;
    siblings.iter().position(|child| *child == id)
}

fn port_mut(node: &mut Node) -> Option<&mut Option<u16>> {
    match &mut node.kind {
        NodeKind::Connection(host) => Some(&mut host.port),
        NodeKind::Folder(_) => None,
    }
}

fn port_of(node: &Node) -> Option<u16> {
    match &node.kind {
        NodeKind::Connection(host) => host.port,
        NodeKind::Folder(_) => None,
    }
}

/// Add and remove tags; returns those the host got and those it lost.
fn change_tags(
    tree: &mut ConnectionTree,
    id: NodeId,
    add: &[String],
    remove: &[String],
) -> Result<(Vec<String>, Vec<String>)> {
    let has = tree.effective_tags(id)?;
    let own = match tree.get(id) {
        Some(node) => node.tags.clone(),
        None => return Ok((Vec::new(), Vec::new())),
    };
    // One that comes from a folder is there already.
    let added: Vec<String> = add
        .iter()
        .filter(|tag| !has_tag(&has, tag) && !has_tag(remove, tag))
        .cloned()
        .collect();
    let (removed, kept): (Vec<_>, Vec<_>) = own.into_iter().partition(|tag| has_tag(remove, tag));
    if !added.is_empty() || !removed.is_empty() {
        tree.set_tags(id, kept.iter().chain(&added))?;
    }
    Ok((added, removed))
}

fn move_all(tree: &mut ConnectionTree, nodes: &[NodeId], to: MoveTo) -> Result<Vec<Place>> {
    let mut places = Vec::new();
    let mut gap = to.index;
    for &id in nodes {
        let parent = tree.get(id).ok_or(CoreError::NodeNotFound(id))?.parent;
        // Already there, and no place in the list was asked for.
        if gap.is_none() && parent == to.parent {
            continue;
        }
        let index = position(tree, parent, id).unwrap_or_default();
        tree.move_node(id, to.parent, gap)?;
        places.push(Place { id, parent, index });
        // The next one goes right behind.
        gap = gap.and(position(tree, to.parent, id).map(|at| at + 1));
    }
    Ok(places)
}

/// Make `change` to every selected host. On an error the tree may be changed
/// in part and must not be saved.
pub fn apply(
    tree: &mut ConnectionTree,
    ids: &[NodeId],
    change: &BulkChange,
) -> Result<BulkOutcome> {
    let (top, hosts) = selection(tree, ids)?;
    // First, because the inherited protocol can depend on the folder.
    let places = match change.move_to {
        Some(to) => move_all(tree, &top, to)?,
        None => Vec::new(),
    };
    // Sorted, so the protocol comes first: it decides which others fit.
    let fields: BTreeSet<BulkField> = change.fields.iter().copied().collect();
    let mut counts: Vec<(BulkField, usize)> = fields.into_iter().map(|field| (field, 0)).collect();
    let (mut icons, mut ports, mut own_passwords, mut tagged) = (0, 0, 0, 0);
    let add_tags = tree.known_tags(&change.add_tags);
    let mut before = Vec::new();
    for &id in &hosts {
        let Some(node) = tree.get(id) else { continue };
        let mut old = Before {
            id,
            settings: node.settings().clone(),
            icon: node.icon.clone(),
            port: port_of(node),
            tags: Default::default(),
        };
        old.tags = change_tags(tree, id, &add_tags, &change.remove_tags)?;
        let mut changed = !old.tags.0.is_empty() || !old.tags.1.is_empty();
        tagged += usize::from(changed);
        for (field, count) in &mut counts {
            if !field.fits(tree.resolve_settings(id)?.protocol) {
                continue;
            }
            let Some(node) = tree.get_mut(id) else {
                continue;
            };
            if !field.copy(&change.settings, node.settings_mut()) {
                continue;
            }
            *count += 1;
            changed = true;
            if *field == BulkField::Username
                && matches!(old.settings.credential, Inheritable::Value(Some(_)))
            {
                own_passwords += 1;
            }
        }
        // A web host has its port in the address, a serial host has none.
        let has_port = !matches!(
            tree.resolve_settings(id)?.protocol,
            Protocol::Web | Protocol::Serial
        );
        let Some(node) = tree.get_mut(id) else {
            continue;
        };
        if let Some(icon) = change.icon.as_ref().filter(|icon| icon.name != node.icon) {
            node.icon = icon.name.clone();
            icons += 1;
            changed = true;
        }
        if let (Some(new), Some(port)) = (change.port.filter(|_| has_port), port_mut(node)) {
            if *port != new.port {
                *port = new.port;
                ports += 1;
                changed = true;
            }
        }
        if changed {
            before.push(old);
        }
    }
    Ok(BulkOutcome {
        hosts,
        changed: before.iter().map(|host| host.id).collect(),
        moved: places.len(),
        fields: counts,
        icons,
        ports,
        tags: tagged,
        own_passwords,
        undo: BulkUndo {
            change: change.clone(),
            hosts: before,
            places,
        },
    })
}

impl BulkUndo {
    /// Put the old values and places back; returns how many nodes that
    /// changed. Deleted nodes and values edited since then are left alone.
    pub fn apply(&self, tree: &mut ConnectionTree) -> usize {
        let mut restored = BTreeSet::new();
        for old in &self.hosts {
            let Some(node) = tree.get_mut(old.id) else {
                continue;
            };
            let (added, removed) = &old.tags;
            let taken_back: BTreeSet<String> = added.iter().map(|tag| tag_key(tag)).collect();
            let lost = removed.iter().filter(|tag| !has_tag(&node.tags, tag));
            let mut tags: Vec<String> = node.tags.iter().chain(lost).cloned().collect();
            tags.retain(|tag| !taken_back.contains(&tag_key(tag)));
            tags.sort_by_key(|tag| tag_key(tag));
            if tags != node.tags {
                node.tags = tags;
                restored.insert(old.id);
            }
            for field in &self.change.fields {
                if field.same(&self.change.settings, node.settings())
                    && field.copy(&old.settings, node.settings_mut())
                {
                    restored.insert(old.id);
                }
            }
            if let Some(icon) = &self.change.icon {
                if icon.name == node.icon && icon.name != old.icon {
                    node.icon.clone_from(&old.icon);
                    restored.insert(old.id);
                }
            }
            if let (Some(new), Some(port)) = (self.change.port, port_mut(node)) {
                if *port == new.port && new.port != old.port {
                    *port = old.port;
                    restored.insert(old.id);
                }
            }
        }
        let target = self.change.move_to.and_then(|to| to.parent);
        // Backwards, so that every index is right again when it is used.
        for old in self.places.iter().rev() {
            let Some(node) = tree.get(old.id) else {
                continue;
            };
            if node.parent != target {
                continue;
            }
            // Within one list, `move_node` counts the node itself too.
            let behind = old.parent == target
                && position(tree, target, old.id).is_some_and(|now| now < old.index);
            let gap = old.index + usize::from(behind);
            // Fails only when the old folder is gone: the node stays.
            if tree.move_node(old.id, old.parent, Some(gap)).is_ok() {
                restored.insert(old.id);
            }
        }
        restored.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::serial::SerialLine;
    use crate::settings::CredentialRef;
    use crate::tree::Connection;

    struct Sample {
        tree: ConnectionTree,
        site: NodeId,
        rack: NodeId,
        other: NodeId,
        /// ssh1 and ssh2 in `site`, rdp in `rack` (inside `site`), web at the top.
        hosts: [NodeId; 4],
    }

    fn host(protocol: Protocol) -> Connection {
        Connection {
            host: "192.0.2.10".into(),
            settings: Settings {
                protocol: Inheritable::Value(protocol),
                ..Settings::default()
            },
            ..Connection::default()
        }
    }

    fn sample() -> Sample {
        let mut tree = ConnectionTree::new();
        let site = tree.add_folder(None, "site").unwrap();
        let other = tree.add_folder(None, "other").unwrap();
        let ssh1 = tree.add_connection(Some(site), "ssh1", host(Protocol::Ssh));
        let rack = tree.add_folder(Some(site), "rack").unwrap();
        let ssh2 = tree.add_connection(Some(site), "ssh2", host(Protocol::Ssh));
        let rdp = tree.add_connection(Some(rack), "rdp", host(Protocol::Rdp));
        let web = tree.add_connection(None, "web", host(Protocol::Web));
        let hosts = [ssh1, ssh2, rdp, web].map(|id| id.unwrap());
        Sample {
            tree,
            site,
            rack,
            other,
            hosts,
        }
    }

    fn user(name: &str) -> BulkChange {
        BulkChange {
            fields: vec![BulkField::Username],
            settings: Settings {
                username: Inheritable::Value(Some(name.into())),
                ..Settings::default()
            },
            ..BulkChange::default()
        }
    }

    fn to(parent: Option<NodeId>, index: Option<usize>) -> BulkChange {
        BulkChange {
            move_to: Some(MoveTo { parent, index }),
            ..BulkChange::default()
        }
    }

    #[test]
    fn a_folder_stands_for_its_hosts_and_each_host_counts_once() {
        let mut s = sample();
        let [ssh1, ssh2, rdp, web] = s.hosts;
        let out = apply(&mut s.tree, &[rdp, s.site, ssh2], &user("ops")).unwrap();
        assert_eq!(out.hosts, [ssh1, rdp, ssh2]);
        assert_eq!(out.changed, out.hosts);
        assert_eq!(out.fields, [(BulkField::Username, 3)]);
        assert!(s.tree.get(s.site).unwrap().settings().username.is_inherit());
        assert!(s.tree.get(web).unwrap().settings().username.is_inherit());
        // The second time there is nothing left to change.
        let again = apply(&mut s.tree, &[s.site], &user("ops")).unwrap();
        assert!(again.changed.is_empty());
    }

    #[test]
    fn only_the_listed_fields_change_and_never_a_password() {
        let mut s = sample();
        let [ssh1, ssh2, ..] = s.hosts;
        let own = Inheritable::Value(Some(CredentialRef("conn:1".into())));
        s.tree.get_mut(ssh1).unwrap().settings_mut().credential = own.clone();
        let mut change = user("ops");
        change.settings.panel = Inheritable::Value(Some("not listed".into()));
        change.settings.credential = Inheritable::Value(Some(CredentialRef("conn:2".into())));
        let out = apply(&mut s.tree, &[ssh1, ssh2], &change).unwrap();
        assert_eq!(out.own_passwords, 1);
        assert_eq!(s.tree.get(ssh1).unwrap().settings().credential, own);
        let second = s.tree.get(ssh2).unwrap().settings();
        assert!(second.credential.is_inherit());
        assert!(second.panel.is_inherit());
        // Nor can a request name one.
        assert!(serde_json::from_str::<BulkField>("\"credential\"").is_err());
        assert!(serde_json::from_str::<BulkField>("\"username\"").is_ok());
    }

    #[test]
    fn a_setting_reaches_only_hosts_with_its_protocol() {
        let mut s = sample();
        let [ssh1, _, rdp, web] = s.hosts;
        let mut change = BulkChange {
            fields: vec![
                BulkField::RdpNoNla,
                BulkField::RdpNoSound,
                BulkField::VncViewOnly,
            ],
            settings: Settings {
                rdp_no_nla: Inheritable::Value(true),
                rdp_no_sound: Inheritable::Value(true),
                vnc_view_only: Inheritable::Value(true),
                protocol: Inheritable::Value(Protocol::Vnc),
                ..Settings::default()
            },
            ..BulkChange::default()
        };
        let all = [s.site, web];
        let out = apply(&mut s.tree.clone(), &all, &change).unwrap();
        assert_eq!(out.changed, [rdp]);
        // With a new protocol, that one decides, wherever it is in the list.
        change.fields.push(BulkField::Protocol);
        let out = apply(&mut s.tree, &all, &change).unwrap();
        assert_eq!(
            out.fields,
            [
                (BulkField::Protocol, 4),
                (BulkField::RdpNoNla, 0),
                (BulkField::RdpNoSound, 0),
                (BulkField::VncViewOnly, 4)
            ]
        );
        let first = s.tree.get(ssh1).unwrap().settings();
        assert!(first.rdp_no_nla.is_inherit());
        // A console cable has a speed, but neither a user name nor a TCP port.
        let mut cable = sample();
        let line = BulkChange {
            fields: vec![
                BulkField::Protocol,
                BulkField::Username,
                BulkField::SerialLine,
            ],
            settings: Settings {
                protocol: Inheritable::Value(Protocol::Serial),
                username: Inheritable::Value(Some("root".into())),
                serial_line: Inheritable::Value(SerialLine {
                    baud: 115_200,
                    ..SerialLine::default()
                }),
                ..Settings::default()
            },
            port: Some(PortChange { port: Some(2222) }),
            ..BulkChange::default()
        };
        let console = cable.hosts[0];
        let out = apply(&mut cable.tree, &[console], &line).unwrap();
        assert_eq!(
            out.fields,
            [
                (BulkField::Protocol, 1),
                (BulkField::Username, 0),
                (BulkField::SerialLine, 1)
            ]
        );
        assert_eq!(out.ports, 0);
        let resolved = cable.tree.resolve_settings(console).unwrap();
        assert_eq!(resolved.serial_line.baud, 115_200);
        // The port of a web host is part of its address.
        let port = BulkChange {
            port: Some(PortChange { port: Some(2222) }),
            ..BulkChange::default()
        };
        let out = apply(&mut sample().tree, &[], &port).unwrap();
        assert_eq!(out.ports, 0);
        let mut fresh = sample();
        let out = apply(&mut fresh.tree, &[fresh.site, fresh.hosts[3]], &port).unwrap();
        assert_eq!((out.ports, out.hosts.len()), (3, 4));
    }

    #[test]
    fn moving_keeps_the_order_and_what_is_inside_a_folder() {
        let mut s = sample();
        let [ssh1, ssh2, rdp, web] = s.hosts;
        let all = [web, rdp, ssh2, s.rack];
        let out = apply(&mut s.tree, &all, &to(Some(s.other), None)).unwrap();
        // `rdp` stays in `rack`, which moves as a whole.
        assert_eq!(out.moved, 3);
        assert_eq!(s.tree.children(Some(s.other)).unwrap(), [s.rack, ssh2, web]);
        assert_eq!(s.tree.children(Some(s.rack)).unwrap(), [rdp]);
        // Already there: nothing to do.
        let again = apply(&mut s.tree, &all, &to(Some(s.other), None)).unwrap();
        assert_eq!(again.moved, 0);
        // A place in the list: all of them, one behind the other.
        apply(&mut s.tree, &[ssh1, web], &to(Some(s.other), Some(1))).unwrap();
        let now = s.tree.children(Some(s.other)).unwrap();
        assert_eq!(now, [s.rack, ssh1, web, ssh2]);
    }

    #[test]
    fn a_folder_does_not_move_into_itself() {
        let mut s = sample();
        let error = apply(&mut s.tree, &[s.site], &to(Some(s.rack), None)).unwrap_err();
        assert!(matches!(error, CoreError::CycleDetected { .. }));
        let missing = NodeId::new();
        let error = apply(&mut s.tree, &[missing], &user("ops")).unwrap_err();
        assert_eq!(error, CoreError::NodeNotFound(missing));
    }

    #[test]
    fn undo_restores_everything() {
        let s = sample();
        let [ssh1, ssh2, rdp, web] = s.hosts;
        let whole = BulkChange {
            fields: vec![BulkField::Username, BulkField::Protocol],
            settings: Settings {
                username: Inheritable::Value(Some("ops".into())),
                protocol: Inheritable::Value(Protocol::Ssh),
                ..Settings::default()
            },
            icon: Some(IconChange {
                name: Some("server".into()),
            }),
            port: Some(PortChange { port: Some(2222) }),
            move_to: Some(MoveTo {
                parent: Some(s.other),
                index: None,
            }),
            add_tags: vec!["ops".into()],
            remove_tags: Vec::new(),
        };
        let within = to(Some(s.site), Some(3));
        let up = to(Some(s.site), Some(0));
        for (ids, change) in [
            (vec![ssh1, ssh2, web, s.rack], whole),
            (vec![ssh1, s.rack], within),
            (vec![ssh2, web], up),
            (vec![rdp, ssh1], to(None, Some(1))),
        ] {
            let mut tree = s.tree.clone();
            let out = apply(&mut tree, &ids, &change).unwrap();
            assert_ne!(tree, s.tree);
            assert!(out.undo.apply(&mut tree) > 0);
            assert_eq!(tree, s.tree);
        }
    }

    #[test]
    fn undo_leaves_later_edits_and_deleted_nodes_alone() {
        let mut s = sample();
        let [ssh1, ssh2, rdp, _] = s.hosts;
        let mut change = user("ops");
        change.move_to = to(Some(s.other), None).move_to;
        let out = apply(&mut s.tree, &[ssh1, ssh2, rdp], &change).unwrap();
        let later = Inheritable::Value(Some("later".to_owned()));
        s.tree.get_mut(ssh1).unwrap().settings_mut().username = later.clone();
        s.tree.move_node(ssh1, None, None).unwrap();
        s.tree.remove(ssh2).unwrap();
        s.tree.remove(s.rack).unwrap();
        assert_eq!(out.undo.apply(&mut s.tree), 1);
        let first = s.tree.get(ssh1).unwrap();
        assert_eq!((first.parent, &first.settings().username), (None, &later));
        // Its folder is gone, its user name is back.
        let last = s.tree.get(rdp).unwrap();
        assert_eq!(last.parent, Some(s.other));
        assert!(last.settings().username.is_inherit());
    }

    #[test]
    fn tags_are_added_removed_and_taken_back() {
        let mut s = sample();
        let [ssh1, ssh2, rdp, web] = s.hosts;
        s.tree.set_tags(s.rack, ["Ceph"]).unwrap();
        s.tree.set_tags(ssh1, ["old", "x"]).unwrap();
        let change = BulkChange {
            add_tags: vec!["ceph".into()],
            remove_tags: vec!["OLD".into()],
            ..BulkChange::default()
        };
        let out = apply(&mut s.tree, &[s.site, web], &change).unwrap();
        let own = |tree: &ConnectionTree, id| tree.get(id).unwrap().tags.clone();
        // rdp has the tag from its folder.
        assert_eq!((out.tags, out.changed), (3, vec![ssh1, ssh2, web]));
        assert_eq!(own(&s.tree, ssh1), ["Ceph", "x"]);
        assert_eq!(own(&s.tree, ssh2), ["Ceph"]);
        assert!(own(&s.tree, rdp).is_empty());

        // A tag added since then stays.
        s.tree.set_tags(ssh2, ["Ceph", "new"]).unwrap();
        assert_eq!(out.undo.apply(&mut s.tree), 3);
        assert_eq!(own(&s.tree, ssh1), ["old", "x"]);
        assert_eq!(own(&s.tree, ssh2), ["new"]);
        assert!(own(&s.tree, web).is_empty());
    }
}
