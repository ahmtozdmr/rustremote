//! Changes of the list: folders and hosts, the trash, going back.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::doc::{Decision, TeamDoc, TeamNode, Trashed, ORDER_STEP};
use crate::error::{Result, TeamError};
use crate::record::RevId;

/// How long something deleted can be brought back (30 days).
pub const KEEP_TRASH: i64 = 30 * DAY;
/// How long a request is looked at (60 days).
pub const KEEP_REQUEST: i64 = 60 * DAY;
/// How long the answer is kept: longer than any request is looked at.
const KEEP_DECISION: i64 = 90 * DAY;
const DAY: i64 = 24 * 60 * 60;

/// A change of one folder or host, with what it was made from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edit {
    /// Its id.
    pub id: Uuid,
    /// What it was; `None` = it is new.
    #[serde(default)]
    pub before: Option<TeamNode>,
    /// What it shall be, `order` does not count; `None` = deleted with
    /// everything in it.
    #[serde(default)]
    pub after: Option<TeamNode>,
}

impl Edit {
    pub(crate) fn clean(&mut self) {
        let nodes = [&mut self.before, &mut self.after];
        nodes.into_iter().flatten().for_each(TeamNode::clean);
    }

    /// What `current` shall become. A choice about SSH algorithms that the person
    /// did not change stays as it is now.
    pub fn result(&self, current: Option<&TeamNode>) -> Option<TeamNode> {
        let mut after = self.after.clone()?;
        if let (Some(now), Some(before)) = (current, &self.before) {
            if before.settings.ssh_algorithms == after.settings.ssh_algorithms {
                after.settings.ssh_algorithms = now.settings.ssh_algorithms.clone();
            }
        }
        Some(after)
    }
}

/// What has happened to a folder or host between two revisions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Happened {
    /// It is new.
    Added,
    /// Something of it is different.
    Changed,
    /// Only its place is different.
    Moved,
    /// It is not there any more.
    Deleted,
}

impl TeamNode {
    /// Everything but the place.
    pub(crate) fn same_content(&self, other: &Self) -> bool {
        (
            &self.name,
            &self.kind,
            &self.settings,
            &self.login,
            &self.icon,
            &self.tags,
        ) == (
            &other.name,
            &other.kind,
            &other.settings,
            &other.login,
            &other.icon,
            &other.tags,
        )
    }

    /// Everything but the position in the folder.
    pub fn same(&self, other: &Self) -> bool {
        self.parent == other.parent && self.same_content(other)
    }
}

impl TeamDoc {
    /// `id` and everything in it; empty when it is not there.
    pub fn subtree(&self, id: Uuid) -> Vec<Uuid> {
        if !self.nodes.contains_key(&id) {
            return Vec::new();
        }
        let mut out = vec![id];
        let mut known = BTreeSet::from([id]);
        let mut at = 0;
        while at < out.len() {
            let parent = Some(out[at]);
            for (child, node) in &self.nodes {
                if node.parent == parent && known.insert(*child) {
                    out.push(*child);
                }
            }
            at += 1;
        }
        out
    }

    /// Number of hosts in the folders `ids`, or of the hosts themselves.
    pub fn hosts_in(&self, ids: &[Uuid]) -> usize {
        let all: BTreeSet<Uuid> = ids.iter().flat_map(|id| self.subtree(*id)).collect();
        all.iter()
            .filter(|id| self.nodes.get(id).is_some_and(|node| !node.is_folder()))
            .count()
    }

    /// Make a change. With `strict` it is refused when somebody else has
    /// changed the same thing since; otherwise an administrator has looked at
    /// the difference and it is made in any case.
    pub fn apply(&mut self, edit: Edit, by: &str, now: i64, strict: bool) -> Result<()> {
        let current = self.nodes.get(&edit.id);
        let after = edit.result(current);
        let Edit { id, before, .. } = edit;
        if strict {
            let same = match (current, &before) {
                (None, None) => true,
                (Some(now), Some(before)) => now.same(before),
                _ => false,
            };
            if !same {
                let name = current.or(before.as_ref()).map(|node| node.name.clone());
                return Err(TeamError::Changed(name.unwrap_or_default()));
            }
        }
        let Some(mut node) = after else {
            self.delete(id, by, now);
            return Ok(());
        };
        if current.is_some_and(|now| now.is_folder() != node.is_folder()) {
            return Err(TeamError::BadContent("folder and host".into()));
        }
        let there = |up: Uuid| self.nodes.get(&up).is_some_and(TeamNode::is_folder);
        if !strict && node.parent.is_some_and(|up| !there(up)) {
            node.parent = None;
        }
        node.order = match current {
            Some(now) if now.parent == node.parent => now.order,
            _ => self.last_order(node.parent).saturating_add(ORDER_STEP),
        };
        node.clean();
        if node.name.is_empty() {
            return Err(TeamError::BadContent("name".into()));
        }
        let old = self.nodes.insert(id, node);
        if let Err(err) = self.check() {
            match old {
                Some(old) => self.nodes.insert(id, old),
                None => self.nodes.remove(&id),
            };
            return Err(err);
        }
        self.trash.remove(&id);
        self.conflicts.remove(&id);
        Ok(())
    }

    /// Put `id` with everything in it into the trash.
    pub fn delete(&mut self, id: Uuid, by: &str, now: i64) {
        for id in self.subtree(id) {
            if let Some(node) = self.nodes.remove(&id) {
                self.conflicts.remove(&id);
                let by = by.to_owned();
                self.trash.insert(id, Trashed { at: now, by, node });
            }
        }
    }

    /// The deleted folders and hosts to offer: not those that went with their
    /// folder. The latest first.
    pub fn trash_tops(&self) -> Vec<Uuid> {
        let went_along = |old: &Trashed| {
            let up = old.node.parent.and_then(|up| self.trash.get(&up));
            up.is_some_and(|up| up.at == old.at)
        };
        let mut tops: Vec<_> = self
            .trash
            .iter()
            .filter(|(_, old)| !went_along(old))
            .map(|(id, old)| (std::cmp::Reverse(old.at), old.node.name.to_lowercase(), *id))
            .collect();
        tops.sort();
        tops.into_iter().map(|(_, _, id)| id).collect()
    }

    /// Bring `id` back with everything that was deleted together with it, into
    /// the folder it was in. A folder that is gone itself comes back empty.
    pub fn restore(&mut self, id: Uuid) -> Result<()> {
        let at = self.trash.get(&id).ok_or(TeamError::Gone)?.at;
        let mut wanted = vec![id];
        let mut next = 0;
        while next < wanted.len() {
            let parent = Some(wanted[next]);
            let below = self.trash.iter().filter(|(child, old)| {
                old.node.parent == parent && old.at == at && !wanted.contains(child)
            });
            let below: Vec<Uuid> = below.map(|(child, _)| *child).collect();
            wanted.extend(below);
            next += 1;
        }
        for id in wanted {
            if let Some(old) = self.trash.remove(&id) {
                self.nodes.insert(id, old.node);
            }
        }
        self.mend(&[]);
        Ok(())
    }

    /// Make the tree hang together again: a folder that is missing comes back
    /// from the trash or one of the `older` states, without what was in it.
    /// What still has no folder goes to the top.
    pub(crate) fn mend(&mut self, older: &[&TeamDoc]) {
        let missing = |doc: &Self| {
            doc.nodes.iter().find_map(|(id, node)| {
                let up = node.parent?;
                let there = doc.nodes.get(&up).is_some_and(TeamNode::is_folder);
                (!there).then_some((*id, up))
            })
        };
        while let Some((id, up)) = missing(self) {
            let trashed = self.trash.get(&up).map(|old| &old.node);
            let folder = trashed
                .or_else(|| older.iter().find_map(|doc| doc.nodes.get(&up)))
                .filter(|node| node.is_folder() && !self.nodes.contains_key(&up))
                .cloned();
            if let Some(folder) = folder {
                self.trash.remove(&up);
                self.nodes.insert(up, folder);
            } else if let Some(node) = self.nodes.get_mut(&id) {
                node.parent = None;
            }
        }
        let ids: Vec<Uuid> = self.nodes.keys().copied().collect();
        for id in ids {
            let mut up = self.nodes.get(&id).and_then(|node| node.parent);
            for _ in 0..self.nodes.len() {
                match up {
                    Some(parent) if parent == id => {
                        if let Some(node) = self.nodes.get_mut(&id) {
                            node.parent = None;
                        }
                        break;
                    }
                    Some(parent) => up = self.nodes.get(&parent).and_then(|node| node.parent),
                    None => break,
                }
            }
        }
    }

    /// Move folders and hosts into `parent`, in front of `before` or to the
    /// end.
    pub fn relocate(
        &mut self,
        ids: &[Uuid],
        parent: Option<Uuid>,
        before: Option<Uuid>,
    ) -> Result<()> {
        let inside: BTreeSet<Uuid> = ids.iter().flat_map(|id| self.subtree(*id)).collect();
        if ids.iter().any(|id| !self.nodes.contains_key(id)) {
            return Err(TeamError::Gone);
        }
        if let Some(up) = parent {
            if inside.contains(&up) {
                return Err(TeamError::BadContent("a folder is in itself".into()));
            }
            if !self.nodes.get(&up).is_some_and(TeamNode::is_folder) {
                return Err(TeamError::Gone);
            }
        }
        // What is moved with its folder stays in it.
        let moved: Vec<Uuid> = ids
            .iter()
            .copied()
            .filter(|id| {
                !ids.iter()
                    .any(|other| other != id && self.subtree(*other).contains(id))
            })
            .collect();
        let mut row = self.children(parent);
        row.retain(|id| !moved.contains(id));
        let at = before
            .and_then(|before| row.iter().position(|id| *id == before))
            .unwrap_or(row.len());
        let order = |id: Option<&Uuid>| id.and_then(|id| self.nodes.get(id)).map(|n| n.order);
        let count = moved.len() as i64 + 1;
        let low = at.checked_sub(1).and_then(|at| order(row.get(at)));
        let high = order(row.get(at));
        let (low, high) = match (low, high) {
            (Some(low), Some(high)) => (low, high),
            (Some(low), None) => (low, low.saturating_add(ORDER_STEP.saturating_mul(count))),
            (None, Some(high)) => (high.saturating_sub(ORDER_STEP.saturating_mul(count)), high),
            (None, None) => (0, ORDER_STEP.saturating_mul(count)),
        };
        let step = high.saturating_sub(low) / count;
        for (i, id) in moved.iter().enumerate() {
            if let Some(node) = self.nodes.get_mut(id) {
                node.parent = parent;
                node.order = low.saturating_add(step.saturating_mul(i as i64 + 1));
            }
        }
        if step == 0 {
            // No room between the neighbours: the whole folder is numbered again.
            row.splice(at..at, moved);
            for (i, id) in row.iter().enumerate() {
                if let Some(node) = self.nodes.get_mut(id) {
                    node.order = (i as i64 + 1).saturating_mul(ORDER_STEP);
                }
            }
        }
        Ok(())
    }

    /// Take the folders and hosts of an `older` revision. What is not in it
    /// goes to the trash; people, rules and administrators stay as they are.
    pub fn go_back(&mut self, older: &TeamDoc, by: &str, now: i64) {
        let gone: Vec<Uuid> = self
            .nodes
            .keys()
            .filter(|id| !older.nodes.contains_key(id))
            .copied()
            .collect();
        for id in gone {
            if let Some(node) = self.nodes.remove(&id) {
                let by = by.to_owned();
                self.trash.insert(id, Trashed { at: now, by, node });
            }
        }
        self.trash.retain(|id, _| !older.nodes.contains_key(id));
        self.conflicts.clear();
        self.nodes = older.nodes.clone();
    }

    /// Settle a conflict: `other` takes the other version, otherwise the one in
    /// the list stays.
    pub fn settle(&mut self, id: Uuid, other: bool, by: &str, now: i64) -> Result<()> {
        let conflict = self.conflicts.remove(&id).ok_or(TeamError::Gone)?;
        match conflict.other {
            _ if !other => Ok(()),
            None => {
                self.delete(id, by, now);
                Ok(())
            }
            after => {
                let before = None;
                self.apply(Edit { id, before, after }, by, now, false)
            }
        }
    }

    /// Answer a request.
    pub fn decide(&mut self, id: RevId, ok: bool, now: i64) {
        self.decided.insert(id, Decision { ok, at: now });
    }

    /// Forget what is too old to be of use.
    pub fn sweep(&mut self, now: i64) {
        self.trash.retain(|_, old| old.at + KEEP_TRASH > now);
        self.decided.retain(|_, old| old.at + KEEP_DECISION > now);
        self.conflicts.retain(|id, _| self.nodes.contains_key(id));
    }

    /// What is different from an `older` state, with the names. What was added
    /// or deleted together with its folder is not named.
    pub fn since(&self, older: &TeamDoc) -> Vec<(Happened, String)> {
        let along = |node: &TeamNode, there: &TeamDoc| {
            node.parent.is_some_and(|up| !there.nodes.contains_key(&up))
        };
        let mut out = Vec::new();
        for (id, node) in &self.nodes {
            let what = match older.nodes.get(id) {
                None if along(node, older) => continue,
                None => Happened::Added,
                Some(old) if !old.same_content(node) => Happened::Changed,
                Some(old) if (old.parent, old.order) != (node.parent, node.order) => {
                    Happened::Moved
                }
                Some(_) => continue,
            };
            out.push((what, node.name.clone()));
        }
        for (id, node) in &older.nodes {
            if !self.nodes.contains_key(id) && !along(node, self) {
                out.push((Happened::Deleted, node.name.clone()));
            }
        }
        out.sort_by_cached_key(|(_, name)| name.to_lowercase());
        out
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::doc::TeamNodeKind;
    use rustremote_core::Settings;

    pub(crate) fn node(name: &str, kind: TeamNodeKind, parent: Option<Uuid>) -> TeamNode {
        TeamNode {
            parent,
            order: 0,
            name: name.into(),
            kind,
            settings: Settings::default(),
            login: None,
            icon: None,
            tags: Vec::new(),
        }
    }

    pub(crate) fn host(name: &str, parent: Option<Uuid>) -> TeamNode {
        let kind = TeamNodeKind::Host {
            host: format!("{name}.example"),
            port: None,
            description: None,
        };
        node(name, kind, parent)
    }

    impl TeamDoc {
        pub(crate) fn put(&mut self, node: TeamNode) -> Uuid {
            let id = Uuid::new_v4();
            let edit = Edit {
                id,
                before: None,
                after: Some(node),
            };
            self.apply(edit, "A", 1, true).unwrap();
            id
        }

        pub(crate) fn folder(&mut self, name: &str, parent: Option<Uuid>) -> Uuid {
            self.put(node(name, TeamNodeKind::Folder, parent))
        }

        pub(crate) fn host(&mut self, name: &str, parent: Option<Uuid>) -> Uuid {
            self.put(host(name, parent))
        }

        pub(crate) fn names(&self, parent: Option<Uuid>) -> Vec<String> {
            let ids = self.children(parent);
            ids.iter().map(|id| self.nodes[id].name.clone()).collect()
        }

        pub(crate) fn rename(&mut self, id: Uuid, name: &str) {
            self.nodes.get_mut(&id).unwrap().name = name.into();
        }
    }

    #[test]
    fn a_change_made_from_an_old_state_is_refused() {
        let mut doc = TeamDoc::default();
        let id = doc.host("web", None);
        let seen = doc.nodes[&id].clone();
        doc.rename(id, "web1");
        let mut wanted = seen.clone();
        wanted.name = "web2".into();
        let edit = Edit {
            id,
            before: Some(seen.clone()),
            after: Some(wanted),
        };
        let refused = doc.apply(edit.clone(), "A", 2, true);
        assert!(matches!(refused, Err(TeamError::Changed(name)) if name == "web1"));
        assert_eq!(doc.names(None), ["web1"]);
        // An administrator who has seen the difference may.
        doc.apply(edit, "A", 2, false).unwrap();
        assert_eq!(doc.names(None), ["web2"]);

        let gone = Edit {
            id,
            before: Some(seen),
            after: None,
        };
        assert!(doc.apply(gone.clone(), "A", 3, true).is_err());
        doc.apply(gone, "A", 3, false).unwrap();
        assert!(doc.nodes.is_empty());
        // Another position in the folder is no change.
        let id = doc.host("db", None);
        let seen = doc.nodes[&id].clone();
        doc.nodes.get_mut(&id).unwrap().order += 5;
        let edit = Edit {
            id,
            before: Some(seen),
            after: None,
        };
        doc.apply(edit, "A", 4, true).unwrap();
    }

    #[test]
    fn a_refused_change_leaves_nothing_behind() {
        let mut doc = TeamDoc::default();
        let (outer, web) = (doc.folder("Outer", None), doc.host("web", None));
        let inner = doc.folder("Inner", Some(outer));
        let whole = doc.clone();
        for (id, parent) in [(outer, inner), (web, web), (web, Uuid::new_v4())] {
            let mut node = doc.nodes[&id].clone();
            let before = Some(node.clone());
            node.parent = Some(parent);
            let after = Some(node);
            let edit = Edit { id, before, after };
            assert!(doc.apply(edit, "A", 2, true).is_err());
            assert_eq!(doc, whole);
        }
        // A folder cannot turn into a host: what is in it would hang loose.
        let edit = Edit {
            id: outer,
            before: None,
            after: Some(host("x", None)),
        };
        assert!(doc.apply(edit, "A", 2, false).is_err());
        assert_eq!(doc, whole);
    }

    #[test]
    fn what_was_deleted_comes_back_as_it_was() {
        let mut doc = TeamDoc::default();
        let outer = doc.folder("Outer", None);
        let inner = doc.folder("Inner", Some(outer));
        let (web, db) = (doc.host("web", Some(inner)), doc.host("db", Some(inner)));
        assert_eq!(doc.hosts_in(&[outer, web]), 2);
        let whole = doc.nodes.clone();
        doc.delete(db, "Ali", 5);
        doc.delete(outer, "Veli", 9);
        assert!(doc.nodes.is_empty());
        assert_eq!(doc.trash_tops(), [outer, db]);
        assert_eq!(doc.trash[&web].by, "Veli");

        // With what was in it then, not with what had been deleted before.
        doc.restore(outer).unwrap();
        assert_eq!(doc.names(Some(inner)), ["web"]);
        doc.restore(db).unwrap();
        assert_eq!(doc.nodes, whole);
        assert!(doc.trash.is_empty());

        // The folder is gone too: it comes back, the rest of it does not.
        doc.delete(db, "Ali", 5);
        doc.delete(outer, "Veli", 9);
        doc.restore(db).unwrap();
        assert_eq!(doc.names(Some(outer)), ["Inner"]);
        assert_eq!(doc.names(Some(inner)), ["db"]);
        doc.check().unwrap();
        assert!(matches!(doc.restore(db), Err(TeamError::Gone)));
        doc.sweep(9 + KEEP_TRASH - 1);
        assert_eq!(doc.trash.len(), 1);
        doc.sweep(9 + KEEP_TRASH);
        assert!(doc.trash.is_empty());
    }

    #[test]
    fn the_trash_does_not_follow_the_offline_limit() {
        for days in [0, 7, 365] {
            let mut doc = TeamDoc::default();
            doc.policy.offline_days = days;
            let host = doc.host("web", None);
            doc.delete(host, "Ali", 0);
            doc.sweep(KEEP_TRASH - 1);
            assert_eq!(doc.trash.len(), 1);
            doc.sweep(KEEP_TRASH);
            assert!(doc.trash.is_empty());
        }
    }

    #[test]
    fn moving_keeps_the_order() {
        let mut doc = TeamDoc::default();
        let folder = doc.folder("F", None);
        let ids: Vec<Uuid> = ["a", "b", "c", "d"]
            .map(|name| doc.host(name, Some(folder)))
            .to_vec();
        let at = Some(folder);
        doc.relocate(&[ids[3], ids[2]], at, Some(ids[0])).unwrap();
        assert_eq!(doc.names(at), ["d", "c", "a", "b"]);
        doc.relocate(&[ids[3]], at, None).unwrap();
        assert_eq!(doc.names(at), ["c", "a", "b", "d"]);
        // Into the same gap until there is no room.
        for i in 0..100 {
            doc.relocate(&[ids[i % 2]], at, Some(ids[(i + 1) % 2]))
                .unwrap();
            let expected = if i % 2 == 0 { ["a", "b"] } else { ["b", "a"] };
            assert_eq!(doc.names(at)[1..3], expected);
        }
        doc.relocate(&[folder], None, None).unwrap();
        assert!(doc.relocate(&[folder], at, None).is_err());
        assert!(doc.relocate(&[ids[0]], Some(ids[1]), None).is_err());
        // A host that is moved together with its folder stays in it.
        let other = doc.folder("G", None);
        doc.relocate(&[folder, ids[0]], Some(other), None).unwrap();
        assert_eq!(doc.nodes[&ids[0]].parent, at);
        doc.relocate(&[ids[0]], None, None).unwrap();
        assert_eq!(doc.names(None), ["G", "a"]);
        doc.check().unwrap();
    }

    #[test]
    fn going_back_loses_nothing() {
        let mut doc = TeamDoc::default();
        let (a, b) = (doc.host("a", None), doc.host("b", None));
        let old = doc.clone();
        doc.name = "New name".into();
        doc.delete(a, "Ali", 3);
        doc.rename(b, "bb");
        let c = doc.folder("c", None);
        let d = doc.host("d", Some(c));
        let expected = [
            (Happened::Deleted, "a".to_owned()),
            (Happened::Changed, "bb".into()),
            (Happened::Added, "c".into()),
        ];
        assert_eq!(doc.since(&old), expected);
        doc.go_back(&old, "Veli", 4);
        assert_eq!(doc.nodes, old.nodes);
        assert_eq!(doc.name, "New name");
        assert_eq!(doc.trash_tops(), [c]);
        assert!(doc.trash.contains_key(&d));
        assert!(doc.since(&old).is_empty());
    }
}
