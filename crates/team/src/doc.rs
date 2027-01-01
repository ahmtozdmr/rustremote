//! Content of a list: folders and hosts, and how each host is logged in to.

use std::collections::{BTreeMap, BTreeSet};

use rustremote_core::device_kind::clean_device_kind;
use rustremote_core::icons::normalize_icon;
use rustremote_core::jump::remap_jump;
use rustremote_core::management::clean_management;
use rustremote_core::tags::clean_tags;
use rustremote_core::{
    Connection, ConnectionTree, Folder, Inheritable, Node, NodeId, NodeKind, Protocol, Settings,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{Result, TeamError};
use crate::keys::PublicKey;
use crate::record::RevId;
use crate::roster::Roster;
use crate::shared::{Group, Lock, SealCard, SharedLogin};
use crate::spare::person;

/// Newest content this version understands. A list that uses something newer
/// says so in `needs`, and older versions keep the last list they understood.
///
/// A file says the lowest number that is enough for what is in it, see
/// [`TeamDoc::format`], so that a team can update one by one as long as nobody
/// uses anything newer.
pub const FORMAT: u32 = 3;
/// Understood by every version that has shared passwords.
pub(crate) const BASE_FORMAT: u32 = 2;
/// The first format with a choice about SSH algorithms.
const SSH_ALGORITHMS: u32 = 3;

const MAX_NODES: usize = 50_000;
const MAX_MEMBERS: usize = 10_000;
pub(crate) const MAX_NAME: usize = 200;
const MAX_HOST: usize = 2000;
/// Distance between two neighbours, so that a move changes only the moved node.
pub(crate) const ORDER_STEP: i64 = 1 << 20;

/// How a host of the list is logged in to. A host that says nothing takes the
/// choice of its folder; without any the person logs in on their own.
///
/// The three never stand in for each other: a domain password must not end up
/// at an iDRAC because a shared one is missing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TeamLogin {
    /// Everybody uses a login of their own for this host.
    Own {
        /// User name to start with, such as `root`. Never a personal one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        username: Option<String>,
    },
    /// The person's account in this domain, from their own vault.
    Domain {
        /// Name of the domain, nothing else.
        domain: String,
    },
    /// An account that exists once on the device, see [`crate::shared`].
    Shared {
        /// Id of the shared login.
        login: Uuid,
    },
}

impl Default for TeamLogin {
    fn default() -> Self {
        Self::Own { username: None }
    }
}

/// Folder or host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TeamNodeKind {
    /// Holds other nodes.
    Folder,
    /// A connection.
    Host {
        /// Name, address or URL.
        host: String,
        /// Port, if not the usual one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        port: Option<u16>,
        /// Notes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        description: Option<String>,
    },
}

/// A folder or host of the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamNode {
    /// Folder it is in; `None` = directly in the list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<Uuid>,
    /// Position among its neighbours.
    pub order: i64,
    /// Name.
    pub name: String,
    /// Folder or host.
    #[serde(flatten)]
    pub kind: TeamNodeKind,
    /// Connection settings without anything personal, see [`clean_settings`].
    #[serde(default)]
    pub settings: Settings,
    /// Login; `None` = that of the folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login: Option<TeamLogin>,
    /// Icon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Tags.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

impl TeamNode {
    /// Whether it is a folder.
    pub fn is_folder(&self) -> bool {
        matches!(self.kind, TeamNodeKind::Folder)
    }

    /// The format needed to understand it. A new setting that every program of
    /// the team has to know gets a new format here.
    pub(crate) fn format(&self) -> u32 {
        if self.settings.ssh_algorithms.is_inherit() {
            BASE_FORMAT
        } else {
            SSH_ALGORITHMS
        }
    }
}

/// A deleted folder or host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trashed {
    /// When (Unix seconds).
    pub at: i64,
    /// Name of the administrator.
    pub by: String,
    /// What it was.
    pub node: TeamNode,
}

/// The other version of a node that two administrators changed at the same
/// time. The one in the list counts until somebody decides.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conflict {
    /// Who made the version in the list.
    pub kept_by: String,
    /// Who made the other one.
    pub other_by: String,
    /// The other version; `None` = deleted.
    pub other: Option<TeamNode>,
}

/// Somebody who uses the list, confirmed by an administrator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    /// Name.
    pub name: String,
    /// When they were confirmed (Unix seconds).
    pub since: i64,
}

/// Answer to a request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    /// Accepted.
    pub ok: bool,
    /// When (Unix seconds).
    pub at: i64,
}

/// Rules an administrator can change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Policy {
    /// Members may propose changes.
    pub proposals: bool,
    /// Days without a look at the store after which members lose the shared
    /// passwords until the next one; 0 = never.
    pub offline_days: u32,
    /// Everybody's program reports which hosts of the list were opened.
    pub usage_log: bool,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            proposals: true,
            offline_days: 30,
            usage_log: false,
        }
    }
}

/// One revision of the list, complete.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamDoc {
    /// Version of the format needed to understand this content.
    pub needs: u32,
    /// Name of the list.
    pub name: String,
    /// When it was saved (Unix seconds, clock of the administrator).
    pub saved_at: i64,
    /// The revisions this one contains, the newest ones of the past.
    #[serde(default)]
    pub merged: BTreeSet<RevId>,
    /// Who may change the list.
    pub roster: Roster,
    /// Folders and hosts.
    #[serde(default)]
    pub nodes: BTreeMap<Uuid, TeamNode>,
    /// What was deleted lately.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub trash: BTreeMap<Uuid, Trashed>,
    /// Nodes with a second version nobody has decided about.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub conflicts: BTreeMap<Uuid, Conflict>,
    /// The people who use the list, by their key. Administrators are in
    /// `roster`, and need not be here.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub members: BTreeMap<PublicKey, Member>,
    /// Requests that were answered.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub decided: BTreeMap<RevId, Decision>,
    /// Rules.
    #[serde(default)]
    pub policy: Policy,
    /// Keys the shared passwords are locked to, by person.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub cards: BTreeMap<PublicKey, SealCard>,
    /// Who may use which shared logins.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub groups: BTreeMap<Uuid, Group>,
    /// Keys of the groups.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub locks: BTreeMap<Uuid, Lock>,
    /// The shared logins.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub shared: BTreeMap<Uuid, SharedLogin>,
}

#[derive(Deserialize)]
struct Needs {
    needs: u32,
}

/// Remove what is personal: a list never brings a login, a key file or a colour.
pub fn clean_settings(settings: &mut Settings) {
    settings.username = Inheritable::Inherit;
    settings.domain = Inheritable::Inherit;
    settings.credential = Inheritable::Inherit;
    settings.ssh_auth = Inheritable::Inherit;
    settings.color = Inheritable::Inherit;
    if !clean_management(&mut settings.management) {
        settings.management = Inheritable::Inherit;
    }
    clean_device_kind(&mut settings.device_kind);
}

/// One line without control characters.
pub(crate) fn short(text: &str, max: usize) -> String {
    let line = text.chars().map(|c| if c.is_control() { ' ' } else { c });
    let line: String = line.take(max).collect();
    line.trim().to_owned()
}

/// A user name of an account that exists on the device, not in a domain.
fn local_user(name: &str) -> Option<String> {
    let name = short(name, MAX_NAME);
    (!name.is_empty() && !name.contains(['\\', '@'])).then_some(name)
}

impl TeamNode {
    /// Bring everything into the form it has in a list.
    pub fn clean(&mut self) {
        self.name = short(&self.name, MAX_NAME);
        self.icon = self.icon.as_deref().and_then(normalize_icon);
        self.tags = clean_tags(std::mem::take(&mut self.tags));
        clean_settings(&mut self.settings);
        if let TeamNodeKind::Host {
            host, description, ..
        } = &mut self.kind
        {
            *host = short(host, MAX_HOST);
            if description.as_deref().is_some_and(|d| d.trim().is_empty()) {
                *description = None;
            }
        }
        match &mut self.login {
            Some(TeamLogin::Own { username }) => {
                *username = username.as_deref().and_then(local_user);
            }
            Some(TeamLogin::Domain { domain }) => {
                *domain = short(domain, MAX_NAME);
                if domain.is_empty() {
                    self.login = None;
                }
            }
            Some(TeamLogin::Shared { .. }) | None => {}
        }
    }
}

impl TeamDoc {
    /// Read the content of a file.
    pub fn from_json(json: &[u8]) -> Result<Self> {
        let Needs { needs } = serde_json::from_slice(json)?;
        if needs > FORMAT {
            return Err(TeamError::Newer);
        }
        let mut doc: Self = serde_json::from_slice(json)?;
        doc.clean();
        doc.check()?;
        Ok(doc)
    }

    /// The format needed to understand this content, also what can come back
    /// from the trash or a conflict.
    pub(crate) fn format(&self) -> u32 {
        let others = self.conflicts.values().filter_map(|c| c.other.as_ref());
        self.nodes
            .values()
            .chain(self.trash.values().map(|old| &old.node))
            .chain(others)
            .map(TeamNode::format)
            .max()
            .unwrap_or(BASE_FORMAT)
    }

    /// Rules an administrator's program already kept; not taken on trust.
    pub(crate) fn clean(&mut self) {
        self.name = short(&self.name, MAX_NAME);
        self.nodes.values_mut().for_each(TeamNode::clean);
        for old in self.trash.values_mut() {
            old.by = short(&old.by, MAX_NAME);
            old.node.clean();
        }
        for conflict in self.conflicts.values_mut() {
            conflict.kept_by = short(&conflict.kept_by, MAX_NAME);
            conflict.other_by = short(&conflict.other_by, MAX_NAME);
            if let Some(node) = &mut conflict.other {
                node.clean();
            }
        }
        for member in self.members.values_mut() {
            member.name = person(&member.name);
        }
        self.clean_shared();
    }

    /// The tree must hang together.
    pub fn check(&self) -> Result<()> {
        let bad = |what: &str| Err(TeamError::BadContent(what.into()));
        if self.nodes.len() > MAX_NODES || self.trash.len() > MAX_NODES {
            return bad("too many hosts");
        }
        if self.members.len() > MAX_MEMBERS {
            return bad("too many people");
        }
        self.check_shared()?;
        for (id, node) in &self.nodes {
            let mut up = node.parent;
            let mut steps = 0;
            while let Some(parent) = up {
                match self.nodes.get(&parent) {
                    Some(folder) if folder.is_folder() => up = folder.parent,
                    _ => return bad("a folder is missing"),
                }
                steps += 1;
                if parent == *id || steps > self.nodes.len() {
                    return bad("a folder is in itself");
                }
            }
        }
        Ok(())
    }

    /// Nodes in `parent`, in their order.
    pub fn children(&self, parent: Option<Uuid>) -> Vec<Uuid> {
        let mut found: Vec<_> = self
            .nodes
            .iter()
            .filter(|(_, node)| node.parent == parent)
            .map(|(id, node)| (node.order, *id))
            .collect();
        found.sort_unstable();
        found.into_iter().map(|(_, id)| id).collect()
    }

    /// The login that counts for `id`: its own choice or the nearest folder's.
    pub fn login_of(&self, id: Uuid) -> TeamLogin {
        let mut at = self.nodes.get(&id);
        for _ in 0..=self.nodes.len() {
            let Some(node) = at else { break };
            if let Some(login) = &node.login {
                return login.clone();
            }
            at = node.parent.and_then(|parent| self.nodes.get(&parent));
        }
        TeamLogin::default()
    }

    /// The list as nodes of a connection tree, below a folder with id `root`.
    pub fn to_nodes(&self, root: NodeId) -> Vec<Node> {
        let mut below: BTreeMap<Option<Uuid>, Vec<(i64, Uuid)>> = BTreeMap::new();
        for (id, node) in &self.nodes {
            below
                .entry(node.parent)
                .or_default()
                .push((node.order, *id));
        }
        let mut children = |parent: Option<Uuid>| -> Vec<NodeId> {
            let mut found = below.remove(&parent).unwrap_or_default();
            found.sort_unstable();
            found.into_iter().map(|(_, id)| NodeId(id)).collect()
        };
        // Nothing of the personal defaults reaches a host of the team.
        let settings = Settings {
            username: Inheritable::Value(None),
            domain: Inheritable::Value(None),
            credential: Inheritable::Value(None),
            ssh_auth: Inheritable::Value(Default::default()),
            jump: Inheritable::Value(None),
            ..Settings::default()
        };
        let mut out = vec![Node {
            id: root,
            parent: None,
            name: self.name.clone(),
            kind: NodeKind::Folder(Folder {
                settings,
                expanded: true,
                children: children(None),
            }),
            icon: None,
            is_favorite: false,
            tags: Vec::new(),
        }];
        for (id, node) in &self.nodes {
            let kind = match &node.kind {
                TeamNodeKind::Folder => NodeKind::Folder(Folder {
                    settings: node.settings.clone(),
                    expanded: false,
                    children: children(Some(*id)),
                }),
                TeamNodeKind::Host {
                    host,
                    port,
                    description,
                } => NodeKind::Connection(Connection {
                    host: host.clone(),
                    port: *port,
                    description: description.clone(),
                    settings: node.settings.clone(),
                }),
            };
            out.push(Node {
                id: NodeId(*id),
                parent: Some(node.parent.map_or(root, NodeId)),
                name: node.name.clone(),
                kind,
                icon: node.icon.clone(),
                is_favorite: false,
                tags: node.tags.clone(),
            });
        }
        out
    }

    /// Copy the folders and hosts `picked` of a personal tree into the list,
    /// with everything below them. What they take from the folders above is
    /// written into them. No password, key file, colour or domain user comes
    /// along; a host with a domain becomes one for "my own domain account". Hosts
    /// go through the copy of their jump server; one that is not copied stays named,
    /// so that nobody connects directly without knowing.
    pub fn copy_from(
        &mut self,
        tree: &ConnectionTree,
        picked: &[NodeId],
        parent: Option<Uuid>,
    ) -> Result<Vec<Uuid>> {
        let bad = |_| TeamError::BadContent("tree".into());
        let chosen: BTreeSet<NodeId> = picked.iter().copied().collect();
        let mut order = self.last_order(parent);
        let mut added = Vec::new();
        let mut copies = BTreeMap::new();
        for &id in picked {
            // Already part of a folder that is copied.
            let above = tree.ancestors(id).map_err(bad)?;
            if above.iter().any(|up| chosen.contains(up))
                || added.iter().any(|(from, _)| *from == id)
            {
                continue;
            }
            let mut layers = vec![tree.defaults()];
            layers.extend(
                above
                    .iter()
                    .filter_map(|up| Some(tree.get(*up)?.settings())),
            );
            order += ORDER_STEP;
            let copy = self.copy_node(tree, id, parent, order, &layers, true, &mut copies)?;
            if let Some(node) = self.nodes.get_mut(&copy) {
                node.tags = tree.effective_tags(id).map_err(bad)?;
            }
            added.push((id, copy));
        }
        for copy in copies.values() {
            if let Some(node) = self.nodes.get_mut(copy) {
                remap_jump(&mut node.settings, |id| {
                    copies.get(&id).copied().map(NodeId)
                });
            }
        }
        Ok(added.into_iter().map(|(_, copy)| copy).collect())
    }

    pub(crate) fn last_order(&self, parent: Option<Uuid>) -> i64 {
        self.nodes
            .values()
            .filter(|node| node.parent == parent)
            .map(|node| node.order)
            .max()
            .unwrap_or(0)
    }

    #[allow(clippy::too_many_arguments)]
    fn copy_node(
        &mut self,
        tree: &ConnectionTree,
        id: NodeId,
        parent: Option<Uuid>,
        order: i64,
        layers: &[&Settings],
        top: bool,
        copies: &mut BTreeMap<NodeId, Uuid>,
    ) -> Result<Uuid> {
        let node = tree
            .get(id)
            .ok_or_else(|| TeamError::BadContent("tree".into()))?;
        let own = node.settings();
        let mut layers = layers.to_vec();
        layers.push(own);
        let mut settings = if top { flatten(&layers) } else { own.clone() };
        let login = copied_login(own, &layers, top);
        clean_settings(&mut settings);
        let kind = match &node.kind {
            NodeKind::Folder(_) => TeamNodeKind::Folder,
            NodeKind::Connection(connection) => TeamNodeKind::Host {
                host: connection.host.clone(),
                port: connection.port,
                description: connection.description.clone(),
            },
        };
        let copy = Uuid::new_v4();
        let mut made = TeamNode {
            parent,
            order,
            name: node.name.clone(),
            kind,
            settings,
            login,
            icon: node.icon.clone(),
            tags: node.tags.clone(),
        };
        made.clean();
        self.nodes.insert(copy, made);
        copies.insert(id, copy);
        if let NodeKind::Folder(folder) = &node.kind {
            for (at, child) in folder.children.iter().enumerate() {
                let order = (at as i64 + 1) * ORDER_STEP;
                self.copy_node(tree, *child, Some(copy), order, &layers, false, copies)?;
            }
        }
        Ok(copy)
    }
}

/// The nearest set value of every field.
fn flatten(layers: &[&Settings]) -> Settings {
    let mut out = Settings::default();
    macro_rules! take {
        ($($field:ident),*) => {$(
            for layer in layers {
                if !layer.$field.is_inherit() {
                    out.$field = layer.$field.clone();
                }
            }
        )*};
    }
    take!(
        protocol,
        auto_open_sftp,
        sftp_access,
        sftp_layout,
        reconnect,
        rdp_mode,
        rdp_resolution,
        rdp_no_nla,
        rdp_no_sound,
        rdp_no_clipboard,
        vnc_view_only,
        vnc_no_clipboard,
        web_engine,
        web_ignore_cert_errors,
        web_auto_login,
        management,
        device_kind,
        jump,
        ssh_algorithms,
        panel,
        health_check
    );
    out
}

/// Login of a copied node: only where it says something itself, or at the top.
fn copied_login(own: &Settings, layers: &[&Settings], top: bool) -> Option<TeamLogin> {
    let says = |field: &Inheritable<Option<String>>| match field {
        Inheritable::Value(Some(text)) if !text.trim().is_empty() => Some(text.trim().to_owned()),
        _ => None,
    };
    if !top && says(&own.username).is_none() && says(&own.domain).is_none() {
        return None;
    }
    // The tree defaults are the person's own login: never copied.
    let nearest = |field: fn(&Settings) -> &Inheritable<Option<String>>| {
        layers.iter().skip(1).rev().find_map(|s| says(field(s)))
    };
    let protocol = layers.iter().rev().find_map(|s| match &s.protocol {
        Inheritable::Value(protocol) => Some(*protocol),
        Inheritable::Inherit => None,
    });
    let (username, domain) = (nearest(|s| &s.username), nearest(|s| &s.domain));
    let in_user = username.as_deref().and_then(|user| {
        user.split_once('\\')
            .map(|(domain, _)| domain)
            .or_else(|| user.rsplit_once('@').map(|(_, domain)| domain))
            .map(str::to_owned)
    });
    // The domain field only counts for RDP; `.` is the computer itself.
    let domain = in_user.or(domain.filter(|_| protocol == Some(Protocol::Rdp)));
    match domain.filter(|d| d != "." && !d.trim().is_empty()) {
        Some(domain) => Some(TeamLogin::Domain { domain }),
        None if username.is_none() => None,
        None => Some(TeamLogin::Own { username }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustremote_core::settings::CredentialRef;

    fn text(value: &str) -> Inheritable<Option<String>> {
        Inheritable::Value(Some(value.into()))
    }

    fn host(address: &str, settings: Settings) -> Connection {
        Connection {
            host: address.into(),
            settings,
            ..Connection::default()
        }
    }

    #[test]
    fn a_list_keeps_the_offline_limit_it_was_saved_with() {
        let days = |text: &str| serde_json::from_str::<Policy>(text).unwrap().offline_days;
        let saved = r#"{"proposals":true,"offline_days":7,"usage_log":false}"#;
        assert_eq!(days(saved), 7);
        // Saved before there were shared passwords.
        assert_eq!(days(r#"{"proposals":true}"#), 30);
    }

    #[test]
    fn a_copied_host_goes_through_the_copied_jump_server() {
        let mut tree = ConnectionTree::new();
        let site = tree.add_folder(None, "Site").unwrap();
        let gate = host("192.0.2.1", Settings::default());
        let gate = tree.add_connection(Some(site), "gate", gate).unwrap();
        let far = host("192.0.2.2", Settings::default());
        let far = tree.add_connection(None, "far", far).unwrap();
        let via = |jump| Settings {
            jump: Inheritable::Value(Some(jump)),
            ..Settings::default()
        };
        tree.get_mut(site).unwrap().settings_mut().jump = via(gate).jump;
        let pc = host("192.0.2.3", via(far));
        tree.add_connection(Some(site), "pc", pc).unwrap();

        let mut doc = TeamDoc::default();
        let copied = doc.copy_from(&tree, &[site], None).unwrap()[0];
        let gate = doc.children(Some(copied))[0];
        let jump = |id: Uuid| doc.nodes[&id].settings.jump.clone();
        assert_eq!(jump(copied), Some(NodeId(gate)).into());
        // Not copied: named, so nobody connects directly by accident.
        assert_eq!(jump(doc.children(Some(copied))[1]), Some(far).into());
    }

    #[test]
    fn copying_leaves_everything_personal_behind() {
        let mut tree = ConnectionTree::new();
        tree.defaults_mut().username = text("ahmet-default");
        let outer = tree.add_folder(None, "Company").unwrap();
        let inner = tree.add_folder(Some(outer), "Rack").unwrap();
        tree.set_tags(outer, ["ankara"]).unwrap();
        tree.get_mut(outer).unwrap().settings_mut().protocol = Inheritable::Value(Protocol::Rdp);
        let secret = Settings {
            username: text("FIRMA\\ahmet"),
            credential: Inheritable::Value(Some(CredentialRef("conn:secret".into()))),
            color: text("red"),
            ..Settings::default()
        };
        tree.add_connection(Some(inner), "dc1", host("10.0.0.1", secret))
            .unwrap();
        let root = Settings {
            username: text("root"),
            protocol: Inheritable::Value(Protocol::Ssh),
            ssh_auth: Inheritable::Value(rustremote_core::protocol::SshAuthMethod::PrivateKey {
                path: "C:\\Users\\ahmet\\key".into(),
            }),
            ..Settings::default()
        };
        tree.add_connection(Some(inner), "pve", host("10.0.0.2", root))
            .unwrap();
        tree.add_connection(Some(inner), "plain", host("10.0.0.3", Settings::default()))
            .unwrap();

        let mut doc = TeamDoc::default();
        let copied = doc.copy_from(&tree, &[inner, inner], None).unwrap();
        assert_eq!(copied.len(), 1);
        let json = serde_json::to_string(&doc).unwrap();
        for personal in ["ahmet", "secret", "\"red\"", ".ssh", "Users"] {
            assert!(!json.contains(personal), "{personal} in {json}");
        }
        let rack = &doc.nodes[&copied[0]];
        assert_eq!(rack.tags, ["ankara"]);
        assert_eq!(rack.settings.protocol, Inheritable::Value(Protocol::Rdp));
        let logins: Vec<_> = doc
            .children(Some(copied[0]))
            .into_iter()
            .map(|id| (doc.nodes[&id].name.clone(), doc.login_of(id)))
            .collect();
        let own = |name: Option<&str>| TeamLogin::Own {
            username: name.map(str::to_owned),
        };
        let domain = TeamLogin::Domain {
            domain: "FIRMA".into(),
        };
        assert_eq!(
            logins,
            [
                ("dc1".into(), domain),
                ("pve".into(), own(Some("root"))),
                ("plain".into(), own(None))
            ]
        );
    }

    #[test]
    fn a_foreign_file_cannot_bring_a_login_or_a_loop() {
        let folder = |parent| TeamNode {
            parent,
            order: 1,
            name: "f\nx".into(),
            kind: TeamNodeKind::Folder,
            settings: Settings {
                credential: Inheritable::Value(Some(CredentialRef("own:defaults".into()))),
                ..Settings::default()
            },
            login: Some(TeamLogin::Own {
                username: Some("FIRMA\\x".into()),
            }),
            icon: None,
            tags: Vec::new(),
        };
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let mut doc = TeamDoc {
            needs: 1,
            nodes: BTreeMap::from([(a, folder(None)), (b, folder(Some(a)))]),
            ..TeamDoc::default()
        };
        let read = |doc: &TeamDoc| TeamDoc::from_json(&serde_json::to_vec(doc).unwrap());
        let clean = read(&doc).unwrap();
        assert!(clean.nodes[&a].settings.credential.is_inherit());
        assert_eq!(clean.nodes[&a].name, "f x");
        assert_eq!(clean.login_of(b), TeamLogin::default());

        doc.nodes.get_mut(&a).unwrap().parent = Some(b);
        assert!(matches!(read(&doc), Err(TeamError::BadContent(_))));
        doc.nodes.get_mut(&a).unwrap().parent = Some(Uuid::new_v4());
        assert!(matches!(read(&doc), Err(TeamError::BadContent(_))));
        assert!(matches!(
            TeamDoc::from_json(br#"{"needs":99,"nodes":"new"}"#),
            Err(TeamError::Newer)
        ));
    }

    #[test]
    fn personal_defaults_do_not_reach_team_hosts() {
        let id = Uuid::new_v4();
        let node = TeamNode {
            parent: None,
            order: 1,
            name: "sw1".into(),
            kind: TeamNodeKind::Host {
                host: "10.0.0.1".into(),
                port: None,
                description: None,
            },
            settings: Settings::default(),
            login: None,
            icon: None,
            tags: Vec::new(),
        };
        let doc = TeamDoc {
            nodes: BTreeMap::from([(id, node)]),
            ..TeamDoc::default()
        };
        let root = NodeId(Uuid::new_v4());
        let defaults = Settings {
            username: text("ahmet"),
            domain: text("FIRMA"),
            credential: Inheritable::Value(Some(CredentialRef("own:defaults".into()))),
            ..Settings::default()
        };
        let tree = ConnectionTree::from_parts(defaults, vec![root], doc.to_nodes(root)).unwrap();
        let resolved = tree.resolve_settings(NodeId(id)).unwrap();
        assert_eq!(
            (resolved.username, resolved.domain, resolved.credential),
            (None, None, None)
        );
    }
}
