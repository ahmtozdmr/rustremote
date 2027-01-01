//! Two revisions that were saved at the same time become one state.
//!
//! Compared with the revision both started from, everything that only one of
//! them has changed is taken over. When both have changed the same folder or
//! host, the later file counts and the other version is kept beside it until an
//! administrator decides. Everybody with the same files gets the same result.

use std::collections::{BTreeMap, BTreeSet};

use uuid::Uuid;

use crate::doc::{Conflict, Policy, TeamDoc, TeamNode, Trashed};
use crate::keys::PublicKey;
use crate::shared::{Group, Lock, SharedLogin};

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

fn join_policy(base: Option<&Policy>, low: &Policy, high: &Policy) -> Policy {
    Policy {
        proposals: pick(base.map(|b| b.proposals), low.proposals, high.proposals).0,
        offline_days: pick(
            base.map(|b| b.offline_days),
            low.offline_days,
            high.offline_days,
        )
        .0,
        usage_log: pick(base.map(|b| b.usage_log), low.usage_log, high.usage_log).0,
    }
}

/// People are added and removed one by one. Without a base only those count
/// whom both sides name: rather somebody asks for access than that somebody
/// who was removed gets it back.
fn join_groups(
    base: Option<&BTreeMap<Uuid, Group>>,
    low: &BTreeMap<Uuid, Group>,
    high: &BTreeMap<Uuid, Group>,
) -> BTreeMap<Uuid, Group> {
    let mut out = pick_map(base, low, high, |_, high| high.clone());
    for (id, group) in &mut out {
        let (Some(l), Some(h)) = (low.get(id), high.get(id)) else {
            continue;
        };
        let old = base.map(|base| base.get(id));
        let name = old.flatten().map(|old| &old.name);
        group.name = pick(name, &l.name, &h.name).0.clone();
        let both = l.members.union(&h.members).copied();
        let stays = |person: &PublicKey| {
            let (l, h) = (l.members.contains(person), h.members.contains(person));
            match old {
                Some(old) => {
                    let was = old.is_some_and(|old| old.members.contains(person));
                    pick(Some(was), l, h).0
                }
                None => l && h,
            }
        };
        group.members = both.filter(stays).collect();
    }
    out
}

/// Nothing is ever taken out of a lock, so both can be put together.
fn join_locks(low: &BTreeMap<Uuid, Lock>, high: &BTreeMap<Uuid, Lock>) -> BTreeMap<Uuid, Lock> {
    let mut out = low.clone();
    for (id, lock) in high {
        match out.get_mut(id) {
            Some(known) if known.group == lock.group => {
                let keys = lock.keys.iter().map(|(who, key)| (*who, key.clone()));
                known.keys.extend(keys);
            }
            _ => {
                out.insert(*id, lock.clone());
            }
        }
    }
    out
}

fn join_shared(
    base: Option<&BTreeMap<Uuid, SharedLogin>>,
    low: Side<'_>,
    high: Side<'_>,
) -> BTreeMap<Uuid, SharedLogin> {
    let (l, h) = (&low.doc.shared, &high.doc.shared);
    let ids: BTreeSet<Uuid> = l.keys().chain(h.keys()).copied().collect();
    let mut out = BTreeMap::new();
    for id in ids {
        let old = base.and_then(|base| base.get(&id));
        let login = match (l.get(&id), h.get(&id)) {
            (Some(a), Some(b)) => {
                let (version, both) = pick(old.map(SharedLogin::version), a.version(), b.version());
                let (one, other) = if version == b.version() {
                    (b, a)
                } else {
                    (a, b)
                };
                let mut login = one.clone();
                login.name = pick(old.map(|old| &old.name), &a.name, &b.name).0.clone();
                login.username = pick(old.map(|old| &old.username), &a.username, &b.username)
                    .0
                    .clone();
                login.group = pick(old.map(|old| old.group), a.group, b.group).0;
                if one.version() == other.version() {
                    // The same password. A lock somebody has replaced does not
                    // come back.
                    if old.is_some_and(|old| old.lock() == one.lock()) {
                        login.relock(other);
                    }
                    let known = other.known_to.iter();
                    login
                        .known_to
                        .extend(known.map(|(who, name)| (*who, name.clone())));
                }
                if both {
                    login.rival = Some(low.by.to_owned());
                }
                login
            }
            (Some(one), None) | (None, Some(one)) => {
                // Deleted on the other side; what was changed here stays.
                if old.is_some_and(|old| old.same(one)) {
                    continue;
                }
                one.clone()
            }
            (None, None) => continue,
        };
        out.insert(id, login);
    }
    out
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
                // This choice is joined on its own: changing something else of the
                // host is no decision about it.
                let mut settings = content.settings.clone();
                let choice = |node: &TeamNode| node.settings.ssh_algorithms.clone();
                if let (only, false) = pick(old.map(choice), choice(a), choice(b)) {
                    settings.ssh_algorithms = only;
                }
                let place = |node: &TeamNode| (node.parent, node.order);
                let ((parent, order), _) = pick(old.map(place), place(a), place(b));
                nodes.insert(
                    id,
                    TeamNode {
                        parent,
                        order,
                        settings,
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
        policy: join_policy(base.map(|base| &base.policy), &l.policy, &h.policy),
        cards: pick_map(
            base.map(|base| &base.cards),
            &l.cards,
            &h.cards,
            |_, high| *high,
        ),
        groups: join_groups(base.map(|base| &base.groups), &l.groups, &h.groups),
        locks: join_locks(&l.locks, &h.locks),
        shared: join_shared(base.map(|base| &base.shared), low, high),
    };
    // A login somebody has kept keeps its group.
    for login in out.shared.values() {
        let known = [h, l].into_iter().chain(base);
        let group = known
            .into_iter()
            .find_map(|doc| doc.groups.get(&login.group));
        if let Some(group) = group {
            out.groups.entry(login.group).or_insert_with(|| Group {
                name: group.name.clone(),
                members: BTreeSet::new(),
            });
        }
    }
    let used: BTreeSet<Uuid> = out.shared.values().map(SharedLogin::lock).collect();
    out.locks.retain(|id, _| used.contains(id));
    let older: Vec<&TeamDoc> = base.into_iter().chain([l, h]).collect();
    out.mend(&older);
    out.conflicts.retain(|id, _| out.nodes.contains_key(id));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::Member;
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
    fn the_choice_of_ssh_algorithms_is_joined_on_its_own() {
        use rustremote_core::protocol::SshAlgorithms::{AllowOld, ModernOnly};
        use rustremote_core::Inheritable::{Inherit, Value};
        let mut base = TeamDoc::default();
        let id = base.host("a", None);
        let (mut new, mut old) = (base.clone(), base.clone());
        let choice = |doc: &mut TeamDoc, to| {
            doc.nodes.get_mut(&id).unwrap().settings.ssh_algorithms = to;
        };
        choice(&mut new, Value(ModernOnly));
        old.rename(id, "a2");
        for doc in [joined(&base, &new, &old), joined(&base, &old, &new)] {
            assert_eq!(doc.nodes[&id].settings.ssh_algorithms, Value(ModernOnly));
            assert_eq!(doc.conflicts.len(), 1);
        }
        // Taken away on purpose, or chosen differently.
        let (mut off, mut named) = (new.clone(), new.clone());
        choice(&mut off, Inherit);
        named.rename(id, "a3");
        let doc = joined(&new, &off, &named);
        assert_eq!(doc.nodes[&id].settings.ssh_algorithms, Inherit);
        choice(&mut named, Value(AllowOld));
        let doc = joined(&new, &off, &named);
        assert_eq!(doc.nodes[&id].settings.ssh_algorithms, Value(AllowOld));

        // The same for a proposal.
        let before = Some(base.nodes[&id].clone());
        let after = Some(old.nodes[&id].clone());
        let edit = crate::Edit { id, before, after };
        new.apply(edit, "Ali", 5, false).unwrap();
        assert_eq!(new.nodes[&id].name, "a2");
        assert_eq!(new.nodes[&id].settings.ssh_algorithms, Value(ModernOnly));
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
        ali.policy.proposals = false;
        veli.members.remove(&a);
        veli.members.insert(c, member("c"));
        veli.name = "Net".into();
        for doc in [joined(&base, &ali, &veli), joined(&base, &veli, &ali)] {
            assert_eq!(doc.members.keys().collect::<Vec<_>>(), [&b, &c]);
            assert_eq!((&*doc.name, doc.policy.proposals), ("Net", false));
        }
    }
}
