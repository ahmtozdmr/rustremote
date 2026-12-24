//! Two revisions that were saved at the same time become one state.
//!
//! Compared with the revision both started from, everything that only one of
//! them has changed is taken over. When both have changed the same folder or
//! host, the later file counts and the other version is kept beside it until an
//! administrator decides. Everybody with the same files gets the same result.

use std::collections::{BTreeMap, BTreeSet};

use uuid::Uuid;

use crate::doc::{Conflict, TeamDoc, TeamNode, Trashed};

/// A revision and who saved it.
#[derive(Clone, Copy)]
pub struct Side<'a> {
    /// The content.
    pub doc: &'a TeamDoc,
    /// Name of the administrator.
    pub by: &'a str,
}

/// The value one side has changed; with both, the one of `high` and `true`.
fn pick<T: PartialEq>(base: Option<T>, low: T, high: T) -> (T, bool) {
    if low == high || base.as_ref() == Some(&low) {
        (high, false)
    } else if base.as_ref() == Some(&high) {
        (low, false)
    } else {
        (high, true)
    }
}

/// [`pick`] for every entry. Without a base nothing counts as deleted.
fn pick_map<K: Ord + Copy, V: Clone + PartialEq>(
    base: Option<&BTreeMap<K, V>>,
    low: &BTreeMap<K, V>,
    high: &BTreeMap<K, V>,
    both: impl Fn(&V, &V) -> V,
) -> BTreeMap<K, V> {
    let keys: BTreeSet<K> = low.keys().chain(high.keys()).copied().collect();
    let value = |key: K| {
        let (l, h) = (low.get(&key), high.get(&key));
        match pick(base.map(|base| base.get(&key)), l, h) {
            (_, true) => match (l, h) {
                (Some(l), Some(h)) => Some(both(l, h)),
                (one, other) => one.or(other).cloned(),
            },
            (one, false) => one.cloned(),
        }
    };
    keys.into_iter()
        .filter_map(|key| Some((key, value(key)?)))
        .collect()
}

/// Join `low` and `high`, which have `base` in common. `None`: that revision
/// cannot be read any more; then nothing is taken for deleted that is not in
/// the trash.
pub fn merge(base: Option<&TeamDoc>, low: Side<'_>, high: Side<'_>) -> TeamDoc {
    let (l, h) = (low.doc, high.doc);
    let mut nodes: BTreeMap<Uuid, TeamNode> = BTreeMap::new();
    let mut conflicts = pick_map(
        base.map(|base| &base.conflicts),
        &l.conflicts,
        &h.conflicts,
        |_, high| high.clone(),
    );
    let ids: BTreeSet<Uuid> = l.nodes.keys().chain(h.nodes.keys()).copied().collect();
    for id in ids {
        let old = base.and_then(|base| base.nodes.get(&id));
        let conflict = |kept: &str, by: &str, other: Option<&TeamNode>| Conflict {
            kept_by: kept.to_owned(),
            other_by: by.to_owned(),
            other: other.cloned(),
        };
        match (l.nodes.get(&id), h.nodes.get(&id)) {
            (Some(a), Some(b)) => {
                let content = if a.same_content(b) || old.is_some_and(|old| old.same_content(a)) {
                    b
                } else if old.is_some_and(|old| old.same_content(b)) {
                    a
                } else {
                    conflicts.insert(id, conflict(high.by, low.by, Some(a)));
                    b
                };
                let place = |node: &TeamNode| (node.parent, node.order);
                let ((parent, order), _) = pick(old.map(place), place(a), place(b));
                nodes.insert(
                    id,
                    TeamNode {
                        parent,
                        order,
                        ..content.clone()
                    },
                );
            }
            (Some(one), None) | (None, Some(one)) => {
                let (here, there) = if l.nodes.contains_key(&id) {
                    (low, high)
                } else {
                    (high, low)
                };
                let old = match base {
                    Some(_) => old,
                    None => there.doc.trash.get(&id).map(|old| &old.node),
                };
                match old {
                    // Deleted there and not touched here.
                    Some(old) if old.same(one) => {}
                    // Changed here, deleted there: nothing gets lost.
                    Some(_) => {
                        conflicts.insert(id, conflict(here.by, there.by, None));
                        nodes.insert(id, one.clone());
                    }
                    None => {
                        nodes.insert(id, one.clone());
                    }
                }
            }
            (None, None) => {}
        }
    }
    let newer = |a: &Trashed, b: &Trashed| if a.at > b.at { a.clone() } else { b.clone() };
    let mut trash = pick_map(base.map(|base| &base.trash), &l.trash, &h.trash, newer);
    trash.retain(|id, _| !nodes.contains_key(id));
    let mut out = TeamDoc {
        needs: l.needs.max(h.needs),
        name: pick(base.map(|base| &base.name), &l.name, &h.name)
            .0
            .clone(),
        saved_at: l.saved_at.max(h.saved_at),
        merged: l.merged.union(&h.merged).copied().collect(),
        // One contains the other, or the later one would not have been accepted.
        roster: if l.roster.len() > h.roster.len() {
            l.roster.clone()
        } else {
            h.roster.clone()
        },
        nodes,
        trash,
        conflicts,
        members: pick_map(
            base.map(|base| &base.members),
            &l.members,
            &h.members,
            |_, high| high.clone(),
        ),
        decided: pick_map(
            base.map(|base| &base.decided),
            &l.decided,
            &h.decided,
            |_, high| high.clone(),
        ),
        policy: pick(base.map(|base| &base.policy), &l.policy, &h.policy)
            .0
            .clone(),
    };
    let older: Vec<&TeamDoc> = base.into_iter().chain([l, h]).collect();
    out.mend(&older);
    out.conflicts.retain(|id, _| out.nodes.contains_key(id));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::{Member, Policy};
    use crate::keys::PublicKey;

    fn joined(base: &TeamDoc, a: &TeamDoc, b: &TeamDoc) -> TeamDoc {
        let doc = merge(
            Some(base),
            Side { doc: a, by: "Ali" },
            Side { doc: b, by: "Veli" },
        );
        doc.check().unwrap();
        doc
    }

    #[test]
    fn different_hosts_join_by_themselves() {
        let mut base = TeamDoc::default();
        let folder = base.folder("F", None);
        let [a, b, c] = ["a", "b", "c"].map(|name| base.host(name, Some(folder)));
        let (mut ali, mut veli) = (base.clone(), base.clone());
        ali.rename(a, "a2");
        ali.delete(c, "Ali", 2);
        ali.host("new-ali", None);
        veli.rename(b, "b2");
        veli.relocate(&[a], None, None).unwrap();
        veli.host("new-veli", Some(folder));
        for doc in [joined(&base, &ali, &veli), joined(&base, &veli, &ali)] {
            assert_eq!(doc.names(Some(folder)), ["b2", "new-veli"]);
            // Renamed by one, moved by the other: both count.
            let mut top = doc.names(None);
            top.sort();
            assert_eq!(top, ["F", "a2", "new-ali"]);
            assert_eq!(doc.trash_tops(), [c]);
            assert!(doc.conflicts.is_empty());
        }
    }

    #[test]
    fn the_same_host_is_a_question() {
        let mut base = TeamDoc::default();
        let id = base.host("web", None);
        let (mut ali, mut veli) = (base.clone(), base.clone());
        ali.rename(id, "web-ali");
        veli.rename(id, "web-veli");
        let mut doc = joined(&base, &ali, &veli);
        assert_eq!(doc.names(None), ["web-veli"]);
        let asked = &doc.conflicts[&id];
        assert_eq!(asked.other.as_ref().unwrap().name, "web-ali");
        assert_eq!((&*asked.kept_by, &*asked.other_by), ("Veli", "Ali"));
        // The same change twice is no question.
        assert!(joined(&base, &ali, &ali.clone()).conflicts.is_empty());

        let mut other = doc.clone();
        other.settle(id, true, "A", 3).unwrap();
        assert_eq!(other.names(None), ["web-ali"]);
        // Settled by one, while the other has changed another host.
        let mut later = doc.clone();
        later.host("db", None);
        let both = joined(&doc, &other, &later);
        assert!(both.conflicts.is_empty());
        assert_eq!(both.nodes.len(), 2);
        doc.settle(id, false, "A", 3).unwrap();
        assert_eq!(doc.names(None), ["web-veli"]);
        assert!(doc.settle(id, true, "A", 3).is_err());
    }

    #[test]
    fn deleting_never_takes_a_change_with_it() {
        let mut base = TeamDoc::default();
        let folder = base.folder("F", None);
        let (a, b) = (base.host("a", Some(folder)), base.host("b", Some(folder)));
        let (mut ali, mut veli) = (base.clone(), base.clone());
        ali.delete(folder, "Ali", 2);
        veli.rename(a, "a2");
        let c = veli.host("c", Some(folder));
        for doc in [joined(&base, &ali, &veli), joined(&base, &veli, &ali)] {
            assert_eq!(doc.names(None), ["F"]);
            assert_eq!(doc.names(Some(folder)), ["a2", "c"]);
            assert_eq!(doc.trash_tops(), [b]);
            assert_eq!(doc.conflicts.keys().collect::<Vec<_>>(), [&a]);
            assert!(doc.conflicts[&a].other.is_none());
            assert!(!doc.trash.contains_key(&c));
            let mut doc = doc;
            doc.settle(a, true, "A", 3).unwrap();
            assert_eq!(doc.names(Some(folder)), ["c"]);
            assert!(doc.trash.contains_key(&a));
        }
    }

    #[test]
    fn folders_moved_into_each_other_come_apart() {
        let mut base = TeamDoc::default();
        let (x, y) = (base.folder("X", None), base.folder("Y", None));
        let (mut ali, mut veli) = (base.clone(), base.clone());
        ali.relocate(&[x], Some(y), None).unwrap();
        veli.relocate(&[y], Some(x), None).unwrap();
        let (one, two) = (joined(&base, &ali, &veli), joined(&base, &ali, &veli));
        assert_eq!(one, two);
        assert_eq!(one.nodes.len(), 2);
        assert_eq!(one.children(None).len(), 1);
    }

    #[test]
    fn what_was_brought_back_stays() {
        let mut base = TeamDoc::default();
        let (a, b) = (base.host("a", None), base.host("b", None));
        base.delete(a, "Ali", 1);
        let (mut ali, mut veli) = (base.clone(), base.clone());
        ali.restore(a).unwrap();
        veli.rename(b, "b2");
        for doc in [joined(&base, &ali, &veli), joined(&base, &veli, &ali)] {
            assert_eq!(doc.names(None), ["a", "b2"]);
            assert!(doc.trash.is_empty());
        }
    }

    #[test]
    fn without_the_common_revision_nothing_is_lost() {
        let mut base = TeamDoc::default();
        let [a, b, c] = ["a", "b", "c"].map(|name| base.host(name, None));
        let (mut ali, mut veli) = (base.clone(), base.clone());
        ali.rename(a, "a2");
        ali.delete(c, "Ali", 2);
        veli.delete(b, "Veli", 2);
        let doc = merge(
            None,
            Side {
                doc: &ali,
                by: "Ali",
            },
            Side {
                doc: &veli,
                by: "Veli",
            },
        );
        // Both deletions are known from the trash; the name is a question.
        assert_eq!(doc.names(None), ["a"]);
        assert_eq!(doc.conflicts[&a].other.as_ref().unwrap().name, "a2");
        assert_eq!(doc.trash.len(), 2);
    }

    #[test]
    fn people_and_rules_join_too() {
        let member = |name: &str| Member {
            name: name.into(),
            since: 1,
        };
        let [a, b, c] = [1, 2, 3].map(|n| PublicKey([n; 32]));
        let mut base = TeamDoc::default();
        base.members.insert(a, member("a"));
        let (mut ali, mut veli) = (base.clone(), base.clone());
        ali.members.insert(b, member("b"));
        ali.policy = Policy { proposals: false };
        veli.members.remove(&a);
        veli.members.insert(c, member("c"));
        veli.name = "Net".into();
        for doc in [joined(&base, &ali, &veli), joined(&base, &veli, &ali)] {
            assert_eq!(doc.members.keys().collect::<Vec<_>>(), [&b, &c]);
            assert_eq!((&*doc.name, doc.policy.proposals), ("Net", false));
        }
    }
}
