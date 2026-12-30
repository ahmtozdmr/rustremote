//! Connection tree structure, manipulation operations, and settings resolution.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};
use crate::id::NodeId;
use crate::jump::remap_jump;
use crate::protocol::{Protocol, SftpAccess};
use crate::settings::{ResolvedSettings, Settings};
use crate::tags::{clean_tags, tag_key};

/// Data specific to a folder node.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Folder {
    /// Inheritable settings applied to descendants unless overridden.
    pub settings: Settings,
    /// Whether the folder is expanded in the UI tree view.
    pub expanded: bool,
    /// Ordered child node identifiers.
    pub children: Vec<NodeId>,
}

/// Data specific to a leaf connection node.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Connection {
    /// Hostname, IP address, or full URL for [`Protocol::Web`].
    pub host: String,
    /// Explicit TCP port override (`None` uses the resolved protocol default).
    pub port: Option<u16>,
    /// Optional free-form notes or description.
    pub description: Option<String>,
    /// Inheritable settings overriding enclosing folder defaults.
    pub settings: Settings,
}

impl Connection {
    /// Returns the configured port or the standard default port for `protocol`.
    pub fn effective_port(&self, protocol: Protocol) -> u16 {
        self.port.unwrap_or_else(|| protocol.default_port())
    }
}

/// Variant payload for a tree [`Node`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    /// Container node holding ordered child nodes and shared settings.
    Folder(Folder),
    /// Leaf connection endpoint.
    Connection(Connection),
}

/// A single folder or connection entry in a [`ConnectionTree`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Node {
    /// Unique identifier of this node.
    pub id: NodeId,
    /// Parent folder identifier (`None` for root-level nodes).
    pub parent: Option<NodeId>,
    /// Display label in the tree view.
    pub name: String,
    /// Node payload (folder or connection).
    pub kind: NodeKind,
    /// Optional icon name from [`crate::icons::ICONS`]; `None` means protocol default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Pinned to the Favorites section of the tree view.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_favorite: bool,
    /// Tags set on this node; those of a folder count for everything in it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

impl Node {
    /// Borrow the inheritable settings layer owned by this node.
    pub fn settings(&self) -> &Settings {
        match &self.kind {
            NodeKind::Folder(folder) => &folder.settings,
            NodeKind::Connection(connection) => &connection.settings,
        }
    }

    /// Mutably borrow the inheritable settings layer owned by this node.
    pub fn settings_mut(&mut self) -> &mut Settings {
        match &mut self.kind {
            NodeKind::Folder(folder) => &mut folder.settings,
            NodeKind::Connection(connection) => &mut connection.settings,
        }
    }

    /// Returns `true` if this node is a folder.
    pub fn is_folder(&self) -> bool {
        matches!(self.kind, NodeKind::Folder(_))
    }
}

/// Hierarchical store of folders and connections with global default settings.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ConnectionTree {
    nodes: BTreeMap<NodeId, Node>,
    roots: Vec<NodeId>,
    defaults: Settings,
}

impl ConnectionTree {
    /// Create an empty connection tree with default settings.
    pub fn new() -> Self {
        Self::default()
    }

    /// Borrow the global root settings layer.
    pub fn defaults(&self) -> &Settings {
        &self.defaults
    }

    /// Mutably borrow the global root settings layer.
    pub fn defaults_mut(&mut self) -> &mut Settings {
        &mut self.defaults
    }

    /// Look up a node by identifier.
    pub fn get(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(&id)
    }

    /// Mutably look up a node by identifier.
    pub fn get_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        self.nodes.get_mut(&id)
    }

    /// Total number of nodes (folders + connections) in the tree.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Returns `true` when the tree contains no nodes.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Ordered identifiers of root-level nodes.
    pub fn roots(&self) -> &[NodeId] {
        &self.roots
    }

    /// Iterate over all nodes stored in the tree.
    pub fn nodes(&self) -> impl Iterator<Item = &Node> {
        self.nodes.values()
    }

    /// Rebuild a [`ConnectionTree`] from persisted parts, verifying tree invariants.
    pub fn from_parts(defaults: Settings, roots: Vec<NodeId>, nodes: Vec<Node>) -> Result<Self> {
        let mut map = BTreeMap::new();
        for node in nodes {
            let id = node.id;
            if map.insert(id, node).is_some() {
                return Err(CoreError::CorruptTree(format!("duplicate node id: {id}")));
            }
        }

        for &root_id in &roots {
            let root = map
                .get(&root_id)
                .ok_or_else(|| CoreError::CorruptTree(format!("missing root node: {root_id}")))?;
            if root.parent.is_some() {
                return Err(CoreError::CorruptTree(format!(
                    "root node {root_id} has a parent pointer"
                )));
            }
        }

        for node in map.values() {
            if let NodeKind::Folder(folder) = &node.kind {
                for &child_id in &folder.children {
                    let child = map.get(&child_id).ok_or_else(|| {
                        CoreError::CorruptTree(format!(
                            "folder {} references missing child {child_id}",
                            node.id
                        ))
                    })?;
                    if child.parent != Some(node.id) {
                        return Err(CoreError::CorruptTree(format!(
                            "child {child_id} parent mismatch (expected {})",
                            node.id
                        )));
                    }
                }
            }
        }

        let mut visited = std::collections::BTreeSet::new();
        let mut stack: Vec<NodeId> = roots.clone();
        while let Some(id) = stack.pop() {
            if !visited.insert(id) {
                return Err(CoreError::CorruptTree(format!(
                    "node {id} is referenced more than once"
                )));
            }
            if let Some(Node {
                kind: NodeKind::Folder(folder),
                ..
            }) = map.get(&id)
            {
                stack.extend(folder.children.iter().copied());
            }
        }

        if visited.len() != map.len() {
            return Err(CoreError::CorruptTree("unreachable nodes".into()));
        }

        Ok(Self {
            nodes: map,
            roots,
            defaults,
        })
    }

    /// Return the ordered children of `parent` (`None` returns root nodes).
    pub fn children(&self, parent: Option<NodeId>) -> Result<&[NodeId]> {
        match parent {
            None => Ok(&self.roots),
            Some(parent_id) => match self.nodes.get(&parent_id) {
                None => Err(CoreError::NodeNotFound(parent_id)),
                Some(Node {
                    kind: NodeKind::Folder(folder),
                    ..
                }) => Ok(&folder.children),
                Some(_) => Err(CoreError::NotAFolder(parent_id)),
            },
        }
    }

    /// Add a new (expanded) folder under `parent` (or at the root if `None`).
    pub fn add_folder(
        &mut self,
        parent: Option<NodeId>,
        name: impl Into<String>,
    ) -> Result<NodeId> {
        let folder = Folder {
            expanded: true,
            ..Folder::default()
        };
        self.insert(parent, name.into(), NodeKind::Folder(folder))
    }

    /// Add a new connection under `parent` (or at the root if `None`).
    pub fn add_connection(
        &mut self,
        parent: Option<NodeId>,
        name: impl Into<String>,
        connection: Connection,
    ) -> Result<NodeId> {
        self.insert(parent, name.into(), NodeKind::Connection(connection))
    }

    /// Rename an existing node.
    pub fn rename(&mut self, id: NodeId, name: impl Into<String>) -> Result<()> {
        let node = self.nodes.get_mut(&id).ok_or(CoreError::NodeNotFound(id))?;
        node.name = name.into();
        Ok(())
    }

    /// Remove a node and all of its descendants, returning every removed node.
    pub fn remove(&mut self, id: NodeId) -> Result<Vec<Node>> {
        let parent = self
            .nodes
            .get(&id)
            .ok_or(CoreError::NodeNotFound(id))?
            .parent;
        self.detach_from_parent(parent, id);

        let mut removed = Vec::new();
        let mut stack = vec![id];
        while let Some(current_id) = stack.pop() {
            if let Some(node) = self.nodes.remove(&current_id) {
                if let NodeKind::Folder(ref folder) = node.kind {
                    stack.extend(folder.children.iter().copied());
                }
                removed.push(node);
            }
        }
        Ok(removed)
    }

    /// [`ConnectionTree::remove`], keeping what was removed as a tree of its own
    /// with `id` as its only root.
    pub fn take(&mut self, id: NodeId) -> Result<Self> {
        let mut nodes: BTreeMap<NodeId, Node> = self
            .remove(id)?
            .into_iter()
            .map(|node| (node.id, node))
            .collect();
        if let Some(top) = nodes.get_mut(&id) {
            top.parent = None;
        }
        Ok(Self {
            nodes,
            roots: vec![id],
            defaults: Settings::default(),
        })
    }

    /// Put all of `branch` under `parent`, starting at the gap `index`; its
    /// defaults are ignored. Ids stay as they are, unless one of them is taken:
    /// then all get new ones. Returns the ids of the roots of `branch` here.
    pub fn graft(
        &mut self,
        branch: Self,
        parent: Option<NodeId>,
        index: usize,
    ) -> Result<Vec<NodeId>> {
        self.children(parent)?;
        // Nothing may be lost or left hanging if it does not fit together.
        let mut branch = Self::from_parts(
            Settings::default(),
            branch.roots,
            branch.nodes.into_values().collect(),
        )?;
        if branch.nodes.keys().any(|id| self.nodes.contains_key(id)) {
            branch = branch.with_new_ids();
        }
        for root in &branch.roots {
            if let Some(node) = branch.nodes.get_mut(root) {
                node.parent = parent;
            }
        }
        let list = match parent.and_then(|id| self.nodes.get_mut(&id)) {
            Some(Node {
                kind: NodeKind::Folder(folder),
                ..
            }) => &mut folder.children,
            _ => &mut self.roots,
        };
        let at = index.min(list.len());
        list.splice(at..at, branch.roots.iter().copied());
        self.nodes.append(&mut branch.nodes);
        Ok(branch.roots)
    }

    fn with_new_ids(self) -> Self {
        let ids: BTreeMap<NodeId, NodeId> =
            self.nodes.keys().map(|id| (*id, NodeId::new())).collect();
        let new = |id: &NodeId| ids.get(id).copied().unwrap_or(*id);
        let nodes = self.nodes.into_values().map(|mut node| {
            node.id = new(&node.id);
            node.parent = node.parent.as_ref().map(new);
            if let NodeKind::Folder(folder) = &mut node.kind {
                folder.children = folder.children.iter().map(new).collect();
            }
            remap_jump(node.settings_mut(), |id| ids.get(&id).copied());
            (node.id, node)
        });
        Self {
            nodes: nodes.collect(),
            roots: self.roots.iter().map(new).collect(),
            defaults: self.defaults,
        }
    }

    /// Move `id` under `new_parent` (or to the root if `None`). `index` is the gap
    /// before the node currently at that position in the target list; `None` appends.
    pub fn move_node(
        &mut self,
        id: NodeId,
        new_parent: Option<NodeId>,
        index: Option<usize>,
    ) -> Result<()> {
        let old_parent = self
            .nodes
            .get(&id)
            .ok_or(CoreError::NodeNotFound(id))?
            .parent;

        if let Some(target) = new_parent {
            match self.nodes.get(&target) {
                None => return Err(CoreError::NodeNotFound(target)),
                Some(node) if !node.is_folder() => return Err(CoreError::NotAFolder(target)),
                Some(_) => {}
            }

            if target == id {
                return Err(CoreError::CycleDetected { node: id, target });
            }

            let target_ancestors = self.ancestors(target)?;
            if target_ancestors.contains(&id) {
                return Err(CoreError::CycleDetected { node: id, target });
            }
        }

        // `index` is a gap in the target list as it is now (insert before the
        // node currently at `index`). Within the same parent, removing `id`
        // first shifts later gaps down by one.
        let old_pos = self
            .siblings(old_parent)
            .and_then(|list| list.iter().position(|c| *c == id));

        self.detach_from_parent(old_parent, id);

        let index = match (index, old_pos) {
            (Some(pos), Some(old)) if old_parent == new_parent && old < pos => Some(pos - 1),
            (index, _) => index,
        };

        let list = match new_parent {
            None => &mut self.roots,
            Some(target) => match self.nodes.get_mut(&target) {
                Some(Node {
                    kind: NodeKind::Folder(folder),
                    ..
                }) => &mut folder.children,
                Some(_) => return Err(CoreError::NotAFolder(target)),
                None => return Err(CoreError::NodeNotFound(target)),
            },
        };

        match index {
            Some(pos) => {
                let bounded = pos.min(list.len());
                list.insert(bounded, id);
            }
            None => list.push(id),
        }

        if let Some(node) = self.nodes.get_mut(&id) {
            node.parent = new_parent;
        }

        Ok(())
    }

    /// The folder `id` with everything in it. The folders above it stay, without
    /// their other content, so that paths and inherited settings are the same.
    pub fn branch(&self, id: NodeId) -> Result<Self> {
        let folder = self.nodes.get(&id).ok_or(CoreError::NodeNotFound(id))?;
        if !folder.is_folder() {
            return Err(CoreError::NotAFolder(id));
        }
        let mut nodes = BTreeMap::new();
        let mut below = id;
        for above in self.ancestors(id)?.into_iter().rev() {
            if let Some(mut node) = self.nodes.get(&above).cloned() {
                if let NodeKind::Folder(folder) = &mut node.kind {
                    folder.children = vec![below];
                }
                nodes.insert(above, node);
            }
            below = above;
        }
        let mut stack = vec![id];
        while let Some(current) = stack.pop() {
            if let Some(node) = self.nodes.get(&current) {
                if let NodeKind::Folder(folder) = &node.kind {
                    stack.extend(folder.children.iter().copied());
                }
                nodes.insert(current, node.clone());
            }
        }
        Ok(Self {
            nodes,
            roots: vec![below],
            defaults: self.defaults.clone(),
        })
    }

    /// Set the persisted expanded/collapsed state of a folder.
    pub fn set_expanded(&mut self, id: NodeId, expanded: bool) -> Result<()> {
        match self.nodes.get_mut(&id) {
            Some(Node {
                kind: NodeKind::Folder(folder),
                ..
            }) => {
                folder.expanded = expanded;
                Ok(())
            }
            Some(_) => Err(CoreError::NotAFolder(id)),
            None => Err(CoreError::NodeNotFound(id)),
        }
    }

    /// Deep-copy `id` (and its subtree) right after the original, naming the
    /// top-level copy `Kopya - <name>`.
    ///
    /// Returns the new top-level id and every `(original, copy)` pair so the
    /// caller can duplicate node-owned resources such as stored credentials.
    pub fn duplicate_node(&mut self, id: NodeId) -> Result<(NodeId, Vec<(NodeId, NodeId)>)> {
        let parent = self
            .nodes
            .get(&id)
            .ok_or(CoreError::NodeNotFound(id))?
            .parent;
        let mut pairs = Vec::new();
        let copy = self.copy_subtree(id, parent, true, &mut pairs)?;
        // Copies of a folder with its jump server go through the copied one.
        let ids: BTreeMap<NodeId, NodeId> = pairs.iter().copied().collect();
        for copied in ids.values() {
            if let Some(node) = self.nodes.get_mut(copied) {
                remap_jump(node.settings_mut(), |id| ids.get(&id).copied());
            }
        }
        // `insert` appended the copy; place it right after the original.
        let pos = self
            .siblings(parent)
            .and_then(|list| list.iter().position(|c| *c == id))
            .map(|p| p + 1);
        self.move_node(copy, parent, pos)?;
        Ok((copy, pairs))
    }

    fn copy_subtree(
        &mut self,
        id: NodeId,
        parent: Option<NodeId>,
        top: bool,
        pairs: &mut Vec<(NodeId, NodeId)>,
    ) -> Result<NodeId> {
        let node = self
            .nodes
            .get(&id)
            .ok_or(CoreError::NodeNotFound(id))?
            .clone();
        let name = if top {
            format!("Kopya - {}", node.name)
        } else {
            node.name
        };
        let (kind, children) = match node.kind {
            NodeKind::Folder(folder) => (
                NodeKind::Folder(Folder {
                    settings: folder.settings,
                    expanded: folder.expanded,
                    children: Vec::new(),
                }),
                folder.children,
            ),
            other => (other, Vec::new()),
        };
        let copy = self.insert(parent, name, kind)?;
        if let Some(copied) = self.nodes.get_mut(&copy) {
            copied.icon = node.icon;
            copied.tags = node.tags;
        }
        pairs.push((id, copy));
        for child in children {
            self.copy_subtree(child, Some(copy), false, pairs)?;
        }
        Ok(copy)
    }

    fn siblings(&self, parent: Option<NodeId>) -> Option<&Vec<NodeId>> {
        match parent {
            None => Some(&self.roots),
            Some(parent_id) => match self.nodes.get(&parent_id) {
                Some(Node {
                    kind: NodeKind::Folder(folder),
                    ..
                }) => Some(&folder.children),
                _ => None,
            },
        }
    }

    /// Return ancestor folder identifiers ordered from root down to the immediate parent.
    pub fn ancestors(&self, id: NodeId) -> Result<Vec<NodeId>> {
        let mut current = self
            .nodes
            .get(&id)
            .ok_or(CoreError::NodeNotFound(id))?
            .parent;
        let mut chain = Vec::new();
        while let Some(parent_id) = current {
            let parent_node = self
                .nodes
                .get(&parent_id)
                .ok_or(CoreError::NodeNotFound(parent_id))?;
            chain.push(parent_id);
            current = parent_node.parent;
        }
        chain.reverse();
        Ok(chain)
    }

    /// Resolve effective settings for `id` by layering `defaults -> ancestors -> node`.
    pub fn resolve_settings(&self, id: NodeId) -> Result<ResolvedSettings> {
        let ancestor_ids = self.ancestors(id)?;
        let node = self.nodes.get(&id).ok_or(CoreError::NodeNotFound(id))?;

        let mut resolved = ResolvedSettings::default();
        resolved.apply(&self.defaults);
        for ancestor_id in ancestor_ids {
            if let Some(ancestor) = self.nodes.get(&ancestor_id) {
                resolved.apply(ancestor.settings());
            }
        }
        resolved.apply(node.settings());
        Ok(resolved)
    }

    /// Tags `id` has from the folders above it.
    pub fn inherited_tags(&self, id: NodeId) -> Result<Vec<String>> {
        let above = self.ancestors(id)?;
        Ok(clean_tags(
            above
                .iter()
                .filter_map(|id| self.nodes.get(id))
                .flat_map(|node| &node.tags),
        ))
    }

    /// Tags of `id`: its own and those of the folders above it.
    pub fn effective_tags(&self, id: NodeId) -> Result<Vec<String>> {
        let own = &self.nodes.get(&id).ok_or(CoreError::NodeNotFound(id))?.tags;
        Ok(clean_tags(self.inherited_tags(id)?.iter().chain(own)))
    }

    /// `tags` cleaned, each in the spelling the tree uses already.
    pub fn known_tags<S: AsRef<str>>(&self, tags: impl IntoIterator<Item = S>) -> Vec<String> {
        let known: BTreeMap<String, &String> = self
            .nodes
            .values()
            .flat_map(|node| &node.tags)
            .map(|tag| (tag_key(tag), tag))
            .collect();
        clean_tags(tags)
            .into_iter()
            .map(|tag| known.get(&tag_key(&tag)).map_or(tag, |t| (*t).clone()))
            .collect()
    }

    /// Replace the tags set on `id` itself.
    pub fn set_tags<S: AsRef<str>>(
        &mut self,
        id: NodeId,
        tags: impl IntoIterator<Item = S>,
    ) -> Result<()> {
        let node = self.nodes.get_mut(&id).ok_or(CoreError::NodeNotFound(id))?;
        // Its old tags are no model, so that a spelling can be corrected.
        node.tags.clear();
        let tags = self.known_tags(tags);
        if let Some(node) = self.nodes.get_mut(&id) {
            node.tags = tags;
        }
        Ok(())
    }

    /// Returns `true` if a connection should display the SFTP badge icon in the tree.
    pub fn shows_sftp_badge(&self, id: NodeId) -> Result<bool> {
        let node = self.nodes.get(&id).ok_or(CoreError::NodeNotFound(id))?;
        if node.is_folder() {
            return Err(CoreError::NotAConnection(id));
        }
        let resolved = self.resolve_settings(id)?;
        let blocked = resolved.protocol == Protocol::Ssh && resolved.sftp_access == SftpAccess::Off;
        Ok(resolved.protocol.supports_sftp() && resolved.auto_open_sftp && !blocked)
    }

    fn insert(&mut self, parent: Option<NodeId>, name: String, kind: NodeKind) -> Result<NodeId> {
        if let Some(parent_id) = parent {
            match self.nodes.get(&parent_id) {
                None => return Err(CoreError::NodeNotFound(parent_id)),
                Some(node) if !node.is_folder() => return Err(CoreError::NotAFolder(parent_id)),
                Some(_) => {}
            }
        }

        let id = NodeId::new();
        let node = Node {
            id,
            parent,
            name,
            kind,
            icon: None,
            is_favorite: false,
            tags: Vec::new(),
        };
        self.nodes.insert(id, node);

        match parent {
            None => self.roots.push(id),
            Some(parent_id) => {
                if let Some(Node {
                    kind: NodeKind::Folder(folder),
                    ..
                }) = self.nodes.get_mut(&parent_id)
                {
                    folder.children.push(id);
                }
            }
        }

        Ok(id)
    }

    fn detach_from_parent(&mut self, parent: Option<NodeId>, child_id: NodeId) {
        let list = match parent {
            None => Some(&mut self.roots),
            Some(parent_id) => match self.nodes.get_mut(&parent_id) {
                Some(Node {
                    kind: NodeKind::Folder(folder),
                    ..
                }) => Some(&mut folder.children),
                _ => None,
            },
        };
        if let Some(children) = list {
            children.retain(|id| *id != child_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Connection, ConnectionTree, NodeKind};
    use crate::error::CoreError;
    use crate::id::NodeId;
    use crate::inherit::Inheritable;
    use crate::protocol::{Protocol, SftpAccess};
    use crate::settings::ResolvedSettings;

    fn set_folder_settings<F: FnOnce(&mut crate::settings::Settings)>(
        tree: &mut ConnectionTree,
        id: NodeId,
        f: F,
    ) {
        let node = tree.get_mut(id).expect("folder exists");
        if let NodeKind::Folder(folder) = &mut node.kind {
            f(&mut folder.settings);
        } else {
            panic!("expected folder");
        }
    }

    #[test]
    fn resolves_multilayer_inheritance_and_overrides() {
        let mut tree = ConnectionTree::new();
        tree.defaults_mut().username = Inheritable::Value(None);

        let root_conn = tree
            .add_connection(
                None,
                "standalone",
                Connection {
                    host: "solo.local".into(),
                    ..Connection::default()
                },
            )
            .expect("add root conn");
        assert_eq!(
            tree.resolve_settings(root_conn).expect("resolve"),
            ResolvedSettings::default()
        );

        let root_folder = tree.add_folder(None, "Prod").expect("add root folder");
        set_folder_settings(&mut tree, root_folder, |s| {
            s.username = Inheritable::Value(Some("admin".into()));
            s.auto_open_sftp = Inheritable::Value(true);
        });

        let child_folder = tree
            .add_folder(Some(root_folder), "Linux")
            .expect("add child folder");
        set_folder_settings(&mut tree, child_folder, |s| {
            s.username = Inheritable::Value(Some("ops".into()));
        });

        let inherited_conn = tree
            .add_connection(
                Some(child_folder),
                "web-01",
                Connection {
                    host: "10.0.0.10".into(),
                    ..Connection::default()
                },
            )
            .expect("add ssh conn");

        let resolved = tree.resolve_settings(inherited_conn).expect("resolve");
        assert_eq!(resolved.protocol, Protocol::Ssh);
        assert_eq!(resolved.username.as_deref(), Some("ops"));
        assert!(resolved.auto_open_sftp);

        let mut override_conn = Connection {
            host: "10.0.0.11".into(),
            ..Connection::default()
        };
        override_conn.settings.auto_open_sftp = Inheritable::Value(false);
        let override_id = tree
            .add_connection(Some(child_folder), "db-01", override_conn)
            .expect("add override conn");

        let resolved_override = tree.resolve_settings(override_id).expect("resolve");
        assert_eq!(resolved_override.username.as_deref(), Some("ops"));
        assert!(!resolved_override.auto_open_sftp);
    }

    #[test]
    fn a_branch_keeps_the_path_and_the_inherited_settings() {
        let mut tree = ConnectionTree::new();
        let host = |tree: &mut ConnectionTree, parent, name: &str| {
            tree.add_connection(parent, name, Connection::default())
                .unwrap()
        };
        let site = tree.add_folder(None, "Site").unwrap();
        let other = tree.add_folder(None, "Other").unwrap();
        let rack = tree.add_folder(Some(site), "Rack").unwrap();
        let inner = tree.add_folder(Some(rack), "Inner").unwrap();
        set_folder_settings(&mut tree, site, |s| {
            s.username = Inheritable::Value(Some("ops".into()));
        });
        tree.defaults_mut().protocol = Inheritable::Value(Protocol::Rdp);
        let a = host(&mut tree, Some(rack), "a");
        let b = host(&mut tree, Some(inner), "b");
        host(&mut tree, Some(site), "beside");
        host(&mut tree, Some(other), "elsewhere");
        host(&mut tree, None, "root");

        let branch = tree.branch(rack).unwrap();
        assert_eq!(branch.roots(), [site]);
        assert_eq!(branch.children(Some(site)).unwrap(), [rack]);
        assert_eq!(branch.children(Some(rack)).unwrap(), [inner, a]);
        assert_eq!(branch.len(), 5);
        for id in [a, b] {
            assert_eq!(branch.resolve_settings(id), tree.resolve_settings(id));
        }
        // Consistent enough to be saved.
        let nodes = branch.nodes().cloned().collect();
        let roots = branch.roots().to_vec();
        ConnectionTree::from_parts(branch.defaults().clone(), roots, nodes).unwrap();

        assert_eq!(tree.branch(a), Err(CoreError::NotAFolder(a)));
        let gone = NodeId::new();
        assert_eq!(tree.branch(gone), Err(CoreError::NodeNotFound(gone)));
    }

    #[test]
    fn shows_sftp_badge_rules() {
        let mut tree = ConnectionTree::new();
        let folder = tree.add_folder(None, "AutoSftp").expect("add folder");
        set_folder_settings(&mut tree, folder, |s| {
            s.auto_open_sftp = Inheritable::Value(true);
        });

        let ssh_id = tree
            .add_connection(
                Some(folder),
                "ssh-host",
                Connection {
                    host: "ssh.local".into(),
                    ..Connection::default()
                },
            )
            .expect("add ssh");
        assert!(tree.shows_sftp_badge(ssh_id).expect("badge"));
        set_folder_settings(&mut tree, folder, |s| {
            s.sftp_access = Inheritable::Value(SftpAccess::Off);
        });
        assert!(!tree.shows_sftp_badge(ssh_id).expect("badge"));

        let mut rdp = Connection {
            host: "rdp.local".into(),
            ..Connection::default()
        };
        rdp.settings.protocol = Inheritable::Value(Protocol::Rdp);
        let rdp_id = tree
            .add_connection(Some(folder), "rdp-host", rdp)
            .expect("add rdp");
        assert!(!tree.shows_sftp_badge(rdp_id).expect("badge"));

        assert_eq!(
            tree.shows_sftp_badge(folder),
            Err(CoreError::NotAConnection(folder))
        );
    }

    #[test]
    fn move_node_detects_cycles_and_updates_lists() {
        let mut tree = ConnectionTree::new();
        let a = tree.add_folder(None, "A").expect("A");
        let b = tree.add_folder(Some(a), "B").expect("B");
        let c = tree.add_folder(Some(b), "C").expect("C");
        let conn = tree
            .add_connection(
                None,
                "host",
                Connection {
                    host: "h.local".into(),
                    ..Connection::default()
                },
            )
            .expect("conn");
        let sibling = tree
            .add_connection(
                Some(a),
                "sibling",
                Connection {
                    host: "s.local".into(),
                    ..Connection::default()
                },
            )
            .expect("sibling");

        assert_eq!(
            tree.move_node(a, Some(c), None),
            Err(CoreError::CycleDetected { node: a, target: c })
        );
        assert_eq!(
            tree.move_node(a, Some(a), None),
            Err(CoreError::CycleDetected { node: a, target: a })
        );
        assert_eq!(
            tree.move_node(b, Some(conn), None),
            Err(CoreError::NotAFolder(conn))
        );

        tree.move_node(conn, Some(a), Some(0)).expect("valid move");
        assert_eq!(tree.get(conn).expect("conn").parent, Some(a));
        assert_eq!(tree.roots(), &[a]);
        assert_eq!(
            tree.children(Some(a)).expect("children"),
            &[conn, b, sibling]
        );
    }

    #[test]
    fn remove_deletes_subtree_and_detaches_root() {
        let mut tree = ConnectionTree::new();
        let root = tree.add_folder(None, "Root").expect("root");
        let sub = tree.add_folder(Some(root), "Sub").expect("sub");
        tree.add_connection(
            Some(sub),
            "c1",
            Connection {
                host: "1.1.1.1".into(),
                ..Connection::default()
            },
        )
        .expect("c1");
        tree.add_connection(
            Some(root),
            "c2",
            Connection {
                host: "2.2.2.2".into(),
                ..Connection::default()
            },
        )
        .expect("c2");

        let removed = tree.remove(root).expect("remove subtree");
        assert_eq!(removed.len(), 4);
        assert!(tree.is_empty());
        assert!(tree.roots().is_empty());
    }

    #[test]
    fn a_taken_branch_goes_back_as_it_was() {
        let mut tree = ConnectionTree::new();
        let root = tree.add_folder(None, "root").unwrap();
        let first = tree
            .add_connection(Some(root), "first", Connection::default())
            .unwrap();
        let sub = tree.add_folder(Some(root), "sub").unwrap();
        let host = tree
            .add_connection(Some(sub), "host", Connection::default())
            .unwrap();
        tree.add_connection(Some(root), "last", Connection::default())
            .unwrap();
        tree.set_tags(host, ["tag"]).unwrap();
        let before = tree.clone();

        let branch = tree.take(sub).unwrap();
        assert_eq!((branch.len(), branch.roots()), (2, &[sub][..]));
        assert_eq!(tree.len(), 3);
        assert_eq!(tree.graft(branch.clone(), Some(root), 1).unwrap(), [sub]);
        assert_eq!(tree, before);

        // The ids are taken: a second one beside it, complete.
        let again = tree.graft(branch.clone(), None, 99).unwrap()[0];
        assert_ne!(again, sub);
        let copy = tree.children(Some(again)).unwrap()[0];
        assert_eq!(tree.get(copy).unwrap().name, "host");
        assert_eq!(tree.get(copy).unwrap().parent, Some(again));
        assert_eq!(tree.get(copy).unwrap().tags, ["tag"]);
        let nodes = tree.nodes().cloned().collect();
        let checked =
            ConnectionTree::from_parts(tree.defaults().clone(), tree.roots().to_vec(), nodes);
        assert_eq!(checked.unwrap(), tree);

        let before = tree.clone();
        assert_eq!(
            tree.graft(branch.clone(), Some(first), 0),
            Err(CoreError::NotAFolder(first))
        );
        let gone = NodeId::new();
        assert_eq!(
            tree.graft(branch, Some(gone), 0),
            Err(CoreError::NodeNotFound(gone))
        );
        assert_eq!(tree, before);
    }

    #[test]
    fn add_with_unknown_parent_returns_not_found() {
        let mut tree = ConnectionTree::new();
        let missing = NodeId::new();
        assert_eq!(
            tree.add_folder(Some(missing), "bad"),
            Err(CoreError::NodeNotFound(missing))
        );
        assert_eq!(
            tree.add_connection(Some(missing), "bad", Connection::default()),
            Err(CoreError::NodeNotFound(missing))
        );
    }

    #[test]
    fn tree_serde_json_round_trip() {
        let mut tree = ConnectionTree::new();
        let folder = tree.add_folder(None, "DC").expect("folder");
        set_folder_settings(&mut tree, folder, |s| {
            s.auto_open_sftp = Inheritable::Value(true);
            s.username = Inheritable::Value(Some("root".into()));
        });
        tree.add_connection(
            Some(folder),
            "app-1",
            Connection {
                host: "app-1.internal".into(),
                port: Some(2222),
                description: Some("primary app server".into()),
                ..Connection::default()
            },
        )
        .expect("conn");

        let json = serde_json::to_string(&tree).expect("serialize");
        let decoded: ConnectionTree = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(decoded, tree);
    }

    #[test]
    fn from_parts_round_trips_and_validates_invariants() {
        let mut tree = ConnectionTree::new();
        let folder = tree.add_folder(None, "Root").expect("folder");
        let conn = tree
            .add_connection(
                Some(folder),
                "node",
                Connection {
                    host: "10.0.0.1".into(),
                    ..Connection::default()
                },
            )
            .expect("conn");

        let rebuilt = ConnectionTree::from_parts(
            tree.defaults().clone(),
            tree.roots().to_vec(),
            tree.nodes().cloned().collect(),
        )
        .expect("valid from_parts");
        assert_eq!(rebuilt, tree);

        // Dangling child id
        let mut bad_nodes: Vec<_> = tree.nodes().cloned().collect();
        if let Some(n) = bad_nodes.iter_mut().find(|n| n.id == folder) {
            if let NodeKind::Folder(f) = &mut n.kind {
                f.children.push(NodeId::new());
            }
        }
        assert!(matches!(
            ConnectionTree::from_parts(tree.defaults().clone(), tree.roots().to_vec(), bad_nodes),
            Err(CoreError::CorruptTree(_))
        ));

        // Orphan node (not reachable from roots)
        assert!(matches!(
            ConnectionTree::from_parts(
                tree.defaults().clone(),
                Vec::new(),
                tree.nodes().cloned().collect(),
            ),
            Err(CoreError::CorruptTree(_))
        ));

        // Wrong parent pointer
        let mut wrong_parent: Vec<_> = tree.nodes().cloned().collect();
        if let Some(n) = wrong_parent.iter_mut().find(|n| n.id == conn) {
            n.parent = None;
        }
        assert!(matches!(
            ConnectionTree::from_parts(
                tree.defaults().clone(),
                tree.roots().to_vec(),
                wrong_parent,
            ),
            Err(CoreError::CorruptTree(_))
        ));
    }

    #[test]
    fn move_node_reorders_within_same_parent() {
        let mut tree = ConnectionTree::new();
        let a = tree
            .add_connection(None, "a", Connection::default())
            .unwrap();
        let b = tree
            .add_connection(None, "b", Connection::default())
            .unwrap();
        let c = tree
            .add_connection(None, "c", Connection::default())
            .unwrap();
        // `index` is a gap in the current sibling list (drop before the node at
        // that index), as a UI drag-and-drop reports it.
        tree.move_node(a, None, Some(3)).unwrap();
        assert_eq!(tree.roots(), &[b, c, a]);
        tree.move_node(c, None, Some(0)).unwrap();
        assert_eq!(tree.roots(), &[c, b, a]);
        tree.move_node(b, None, Some(2)).unwrap();
        assert_eq!(tree.roots(), &[c, b, a]);
        tree.move_node(b, None, Some(3)).unwrap();
        assert_eq!(tree.roots(), &[c, a, b]);
    }

    #[test]
    fn duplicate_node_copies_subtree_after_original() {
        let mut tree = ConnectionTree::new();
        let f = tree.add_folder(None, "Prod").unwrap();
        let web = tree
            .add_connection(
                Some(f),
                "web",
                Connection {
                    host: "10.0.0.1".into(),
                    ..Connection::default()
                },
            )
            .unwrap();
        let other = tree.add_folder(None, "Other").unwrap();
        tree.set_expanded(f, true).unwrap();

        let (copy, pairs) = tree.duplicate_node(f).unwrap();
        assert_eq!(tree.roots(), &[f, copy, other]);
        assert_eq!(pairs.len(), 2);
        let copy_node = tree.get(copy).unwrap();
        assert_eq!(copy_node.name, "Kopya - Prod");
        let NodeKind::Folder(folder) = &copy_node.kind else {
            panic!("copy is not a folder");
        };
        assert!(folder.expanded);
        assert_eq!(folder.children.len(), 1);
        let child = tree.get(folder.children[0]).unwrap();
        assert_eq!(child.name, "web");
        assert_ne!(child.id, web);
        assert_eq!(child.parent, Some(copy));
        // The original is untouched.
        assert_eq!(tree.children(Some(f)).unwrap(), &[web]);

        let (leaf, _) = tree.duplicate_node(web).unwrap();
        assert_eq!(tree.children(Some(f)).unwrap(), &[web, leaf]);
        assert_eq!(tree.get(leaf).unwrap().name, "Kopya - web");
    }

    #[test]
    fn set_expanded_rejects_connections() {
        let mut tree = ConnectionTree::new();
        let c = tree
            .add_connection(None, "c", Connection::default())
            .unwrap();
        assert!(matches!(
            tree.set_expanded(c, true),
            Err(CoreError::NotAFolder(_))
        ));
    }

    #[test]
    fn tags_of_folders_count_for_what_is_in_them() {
        let mut tree = ConnectionTree::new();
        let site = tree.add_folder(None, "site").unwrap();
        let rack = tree.add_folder(Some(site), "rack").unwrap();
        let host = tree
            .add_connection(Some(rack), "pve1", Connection::default())
            .unwrap();
        let other = tree
            .add_connection(None, "pve2", Connection::default())
            .unwrap();
        tree.set_tags(site, ["Ankara"]).unwrap();
        tree.set_tags(host, ["proxmox", " #Ceph ", "ankara"])
            .unwrap();
        assert_eq!(
            tree.get(host).unwrap().tags,
            ["Ankara", "Ceph", "proxmox"],
            "in the spelling that is used already"
        );
        assert_eq!(
            tree.effective_tags(host).unwrap(),
            ["Ankara", "Ceph", "proxmox"]
        );
        assert_eq!(tree.inherited_tags(host).unwrap(), ["Ankara"]);
        assert_eq!(tree.effective_tags(rack).unwrap(), ["Ankara"]);
        assert!(tree.effective_tags(other).unwrap().is_empty());

        // The only one with this tag can change its spelling.
        tree.set_tags(host, ["CEPH"]).unwrap();
        assert_eq!(tree.get(host).unwrap().tags, ["CEPH"]);

        let (copy, _) = tree.duplicate_node(site).unwrap();
        assert_eq!(tree.get(copy).unwrap().tags, ["Ankara"]);
        let branch = tree.branch(rack).unwrap();
        assert_eq!(branch.effective_tags(host).unwrap(), ["Ankara", "CEPH"]);
    }
}
