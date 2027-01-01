//! A list as one computer knows it, and how it is brought up to date.
//!
//! Every save is a new file that names the revisions it contains. What this
//! computer has accepted stays accepted: the newest revisions are looked for in
//! the store *and* in what is already here. Deleting, replacing or putting back
//! files in the store can therefore never lead to an older list.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::doc::{Member, TeamDoc};
use crate::error::{Result, TeamError};
use crate::keys::{PublicKey, SecretKey};
use crate::merge::{merge, Side};
use crate::record::{open, seal, Kind, RevId};
use crate::request::Requests;
use crate::roster::{Admin, Roster, RosterPin};
use crate::shared::Keys;
use crate::spare::{person, Spare};
use crate::store::{Place, Store};

/// How many revisions back a revision names what it contains. A save that was
/// kept from the others for longer is not merged any more.
const WINDOW: u64 = 200;
/// Files that were looked at and refused; they are not read again.
const MAX_REFUSED: usize = 1000;
/// Clocks are allowed to differ by a day.
const DAY: i64 = 24 * 60 * 60;
/// Files read in one go; more than that is no ordinary list.
const MAX_READS: usize = 500;

/// Where the files of a list are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Location {
    /// A folder on this computer or in the network: a synced SharePoint
    /// library, a network drive.
    Folder {
        /// Folder that holds the folder of the list.
        path: String,
    },
    /// An SFTP server.
    Sftp {
        /// Name or address.
        host: String,
        /// Port.
        port: u16,
        /// Folder on the server.
        path: String,
        /// SHA-256 fingerprint of the host key.
        fingerprint: String,
    },
}

/// A revision that is not contained in any other one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Head {
    /// Its name.
    pub id: RevId,
    /// Who saved it.
    pub signer: PublicKey,
    /// Its content.
    pub doc: TeamDoc,
}

/// Several newest revisions as one state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Joined {
    /// The revisions.
    of: Vec<RevId>,
    /// Every common revision could be read.
    complete: bool,
    doc: TeamDoc,
}

/// Everything this computer keeps about a list. Belongs into the encrypted
/// part of the vault.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamList {
    /// Id of the list.
    pub id: Uuid,
    /// Name from the invitation, until the list is there.
    invited_as: String,
    /// Key the list is encrypted with.
    pub key: SecretKey,
    /// Where it is.
    pub location: Location,
    /// The administrators known from the invitation.
    pin: RosterPin,
    /// The longest chain of administrators seen.
    roster: Roster,
    /// Nothing older is accepted.
    min_rev: u64,
    /// The newest revisions; more than one after two saves at the same time.
    heads: Vec<Head>,
    /// What several of them are together.
    #[serde(default)]
    joined: Option<Joined>,
    /// Files refused for good.
    #[serde(default)]
    refused: BTreeSet<RevId>,
    /// Requests to the administrators.
    #[serde(default)]
    pub requests: Requests,
    /// The shared passwords were taken out of what is stored here; the files
    /// have to be read again.
    #[serde(default)]
    stripped: bool,
    /// When the store was last read without an error.
    pub synced_at: Option<i64>,
}

/// What a look at the store has brought.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RefreshReport {
    /// The list is another one than before.
    pub changed: bool,
    /// Files that were not accepted: not signed by an administrator, damaged.
    pub refused: usize,
    /// Files that could not be read completely, such as ones still being copied.
    pub unfinished: usize,
    /// A file was written by a newer version of the program.
    pub newer: bool,
}

impl TeamList {
    /// Make a new list. `fill` puts the first folders and hosts in. Returns the
    /// list with the file to add to the store under the given name.
    pub fn found(
        name: &str,
        admin: &str,
        me: &Keys,
        location: Location,
        now: i64,
        fill: impl FnOnce(&mut TeamDoc) -> Result<()>,
    ) -> Result<(Self, String, Vec<u8>)> {
        let id = Uuid::new_v4();
        let roster = Roster::found(id, &person(admin), &me.sign);
        let mut list = Self {
            id,
            invited_as: name.to_owned(),
            key: SecretKey::generate(),
            location,
            pin: roster.pin(id),
            roster: roster.clone(),
            min_rev: 0,
            heads: Vec::new(),
            joined: None,
            refused: BTreeSet::new(),
            requests: Requests::default(),
            stripped: false,
            synced_at: Some(now),
        };
        let mut doc = TeamDoc {
            name: name.to_owned(),
            roster,
            ..TeamDoc::default()
        };
        fill(&mut doc)?;
        doc.lock_up(id, me, None)?;
        let (file_name, file, head) = list.seal(doc, me, now)?;
        list.heads = vec![head];
        Ok((list, file_name, file))
    }

    /// The list an invitation leads to, still without content.
    pub fn invited(invite: crate::Invite, location: Location) -> Self {
        Self {
            id: invite.team,
            invited_as: invite.name,
            key: invite.key,
            location,
            pin: invite.pin,
            roster: Roster::default(),
            min_rev: invite.min_rev,
            heads: Vec::new(),
            joined: None,
            refused: BTreeSet::new(),
            requests: Requests::default(),
            stripped: false,
            synced_at: None,
        }
    }

    /// The content that counts, `None` before the first look at the store.
    pub fn doc(&self) -> Option<&TeamDoc> {
        match &self.joined {
            Some(joined) => Some(&joined.doc),
            None => self.heads.iter().max_by_key(|head| head.id).map(|h| &h.doc),
        }
    }

    /// Name of the list.
    pub fn name(&self) -> &str {
        self.doc().map_or(&self.invited_as, |doc| &doc.name)
    }

    /// Number of the newest revision.
    pub fn rev(&self) -> u64 {
        self.heads.iter().map(|head| head.id.rev).max().unwrap_or(0)
    }

    /// The chain of administrators.
    pub fn roster(&self) -> &Roster {
        &self.roster
    }

    /// The administrators; none before the first look at the store.
    pub fn admins(&self) -> Vec<Admin> {
        self.roster.verify(self.id).unwrap_or_default()
    }

    /// The spare keys `who` made that still count. They may have the files.
    pub fn spares_of(&self, who: PublicKey) -> Vec<Admin> {
        let made = |admin: &Admin| self.roster.added_by(admin.key) == Some(who);
        let mut admins = self.admins();
        admins.retain(|admin| admin.is_spare() && made(admin));
        admins
    }

    /// Whether the owner of `key` is an administrator.
    pub fn is_admin(&self, key: PublicKey) -> bool {
        self.admins().iter().any(|admin| admin.key == key)
    }

    /// Whether `who` may not use shared logins for now, because the store was
    /// not reached for longer than the list allows. Somebody who was removed
    /// would otherwise only have to stay away from it. An administrator is
    /// never shut out: when the store is lost, the passwords are with them.
    pub fn shut_out(&self, who: PublicKey, now: i64) -> bool {
        let days = self.doc().map_or(0, |doc| doc.policy.offline_days);
        let fresh = |at: i64| at <= now.saturating_add(DAY) && now < at + i64::from(days) * DAY;
        let old = days != 0 && !self.synced_at.is_some_and(fresh);
        (self.stripped || old) && !self.is_admin(who)
    }

    /// Take the shared passwords out of what is stored here. They come back
    /// with the next look at the store. Returns whether there were any.
    pub fn strip(&mut self) -> bool {
        let joined = self.joined.as_mut().map(|joined| {
            joined.complete = false;
            &mut joined.doc
        });
        let docs = self
            .heads
            .iter_mut()
            .map(|head| &mut head.doc)
            .chain(joined);
        let mut any = false;
        for doc in docs {
            any |= !doc.locks.is_empty();
            doc.locks.clear();
        }
        self.stripped |= any;
        any
    }

    /// Change the list as an administrator. Returns the name of the new file,
    /// the file, the list as it is once the file is in the store, and what
    /// `change` returned.
    pub fn edit<T>(
        &self,
        me: &Keys,
        now: i64,
        change: impl FnOnce(&mut TeamDoc) -> Result<T>,
    ) -> Result<(String, Vec<u8>, Self, T)> {
        if !self.is_admin(me.public()) {
            return Err(TeamError::NotAdmin);
        }
        if self.stripped {
            // The passwords would be missing in the new revision.
            return Err(TeamError::NothingUsable);
        }
        let mut doc = self.doc().cloned().ok_or(TeamError::NothingUsable)?;
        // A revision made before the last change of the administrators.
        if doc.roster.len() < self.roster.len() {
            doc.roster = self.roster.clone();
        }
        let out = change(&mut doc)?;
        doc.sweep(now);
        doc.lock_up(self.id, me, self.doc())?;
        let (name, file, head) = self.seal(doc, me, now)?;
        let mut list = self.clone();
        list.roster = head.doc.roster.clone();
        if !list.is_admin(me.public()) {
            // Nobody would accept the file: its signer is out already.
            return Err(TeamError::LastAdmin);
        }
        list.heads = vec![head];
        list.joined = None;
        list.sweep_requests(now);
        Ok((name, file, list, out))
    }

    /// Sign and encrypt `doc` as the revision after everything known.
    fn seal(&self, mut doc: TeamDoc, me: &Keys, now: i64) -> Result<(String, Vec<u8>, Head)> {
        let rev = self
            .rev()
            .checked_add(1)
            .ok_or_else(|| TeamError::BadContent("revision".into()))?;
        doc.needs = doc.format();
        doc.saved_at = now;
        doc.merged = self
            .heads
            .iter()
            .flat_map(|head| head.doc.merged.iter().copied().chain([head.id]))
            .filter(|id| id.rev + WINDOW >= rev)
            .collect();
        doc.clean();
        doc.check()?;
        let json = Zeroizing::new(serde_json::to_vec(&doc)?);
        let file = seal(Kind::List, self.id, rev, &self.key, &me.sign, &json)?;
        let id = RevId::of(rev, &file);
        let head = Head {
            id,
            signer: me.public(),
            doc,
        };
        Ok((id.file_name(), file, head))
    }

    /// Check one file of the store completely.
    fn accept(&mut self, id: RevId, file: &[u8]) -> Result<Head> {
        let opened = open(Kind::List, self.id, &self.key, file)?;
        if opened.rev != id.rev {
            return Err(TeamError::NotAFile);
        }
        let doc = TeamDoc::from_json(&opened.content)?;
        doc.roster.verify(self.id)?;
        if doc.merged.iter().any(|old| old.rev >= id.rev) {
            return Err(TeamError::BadContent("revision".into()));
        }
        let known = self.roster.pin(self.id);
        let trusted = if self.roster.is_empty() {
            &self.pin
        } else {
            &known
        };
        if doc.roster.contains(self.id, trusted) {
            // From the known administrators on, every change is signed.
            self.roster = doc.roster.clone();
        } else if self.roster.is_empty() || !self.roster.contains(self.id, &doc.roster.pin(self.id))
        {
            return Err(TeamError::OtherAdmins);
        }
        // Counted with the newest administrators: a removed one is out, also
        // with a file that does not mention the removal.
        if !self.is_admin(opened.signer) {
            return Err(TeamError::BadSignature);
        }
        Ok(Head {
            id,
            signer: opened.signer,
            doc,
        })
    }

    /// Look for newer revisions in the store. On an error the list stays as it
    /// was.
    pub async fn refresh<S: Store>(&mut self, store: &S, now: i64) -> Result<RefreshReport> {
        let mut names: Vec<RevId> = store
            .list(&Place::List)
            .await?
            .iter()
            .filter(|entry| !entry.is_dir)
            .filter_map(|entry| RevId::parse(&entry.name))
            .collect();
        if names.is_empty() {
            return Err(TeamError::NoList);
        }
        names.sort_unstable();
        let mut report = RefreshReport::default();
        let mut next = self.clone();
        let known = self.heads.iter();
        let mut found: BTreeMap<RevId, Head> = known.map(|head| (head.id, head.clone())).collect();
        let mut contained: BTreeSet<RevId> = self
            .heads
            .iter()
            .flat_map(|head| head.doc.merged.iter().copied())
            .collect();
        // To be read once more, for the passwords.
        let mut again: BTreeSet<RevId> = match self.stripped {
            true => found.keys().copied().collect(),
            false => BTreeSet::new(),
        };
        let (mut reads, mut problem) = (0, None);
        for id in names.into_iter().rev() {
            let newest = found.keys().next_back().map_or(0, |id| id.rev);
            if id.rev < next.min_rev || id.rev.saturating_add(WINDOW) < newest {
                break;
            }
            let known = found.contains_key(&id) && !again.contains(&id);
            if known || contained.contains(&id) || next.refused.contains(&id) {
                continue;
            }
            reads += 1;
            if reads > MAX_READS {
                break;
            }
            let file = match store.read(&Place::List, &id.file_name()).await {
                Ok(file) => file,
                Err(err) => {
                    report.unfinished += 1;
                    problem.get_or_insert(TeamError::Store(err));
                    continue;
                }
            };
            if RevId::of(id.rev, &file) != id {
                // Still being copied, or damaged: looked at again next time.
                report.unfinished += 1;
                continue;
            }
            match next.accept(id, &file) {
                Ok(head) => {
                    contained.extend(head.doc.merged.iter().copied());
                    found.insert(id, head);
                    again.remove(&id);
                }
                Err(TeamError::Newer) => report.newer = true,
                Err(err) => {
                    report.refused += 1;
                    if next.refused.len() < MAX_REFUSED {
                        next.refused.insert(id);
                    }
                    problem.get_or_insert(err);
                }
            }
        }
        let admins = next.admins();
        next.heads = found
            .into_values()
            .filter(|head| !contained.contains(&head.id))
            .filter(|head| admins.iter().any(|admin| admin.key == head.signer))
            .collect();
        if next.heads.is_empty() {
            return Err(match problem {
                _ if report.newer => TeamError::Newer,
                Some(err) => err,
                None => TeamError::NothingUsable,
            });
        }
        next.stripped = next.heads.iter().any(|head| again.contains(&head.id));
        next.join(store).await;
        next.sweep_requests(now);
        report.changed = next.doc() != self.doc();
        next.synced_at = Some(now);
        *self = next;
        Ok(report)
    }

    /// Name of an administrator, also of a former one.
    fn name_of(&self, key: PublicKey) -> String {
        self.roster.name_of(key).unwrap_or_default().to_owned()
    }

    /// The revisions the newest ones contain, and these themselves.
    fn past(&self) -> BTreeSet<RevId> {
        let merged = self.heads.iter().flat_map(|head| &head.doc.merged);
        merged
            .copied()
            .chain(self.heads.iter().map(|head| head.id))
            .collect()
    }

    /// Make one state of several newest revisions.
    async fn join<S: Store>(&mut self, store: &S) {
        self.heads.sort_unstable_by_key(|head| head.id);
        let of: Vec<RevId> = self.heads.iter().map(|head| head.id).collect();
        let known = self.joined.as_ref();
        if known.is_some_and(|joined| joined.of == of && joined.complete) {
            return;
        }
        self.joined = None;
        let [first, others @ ..] = self.heads.as_slice() else {
            return;
        };
        if others.is_empty() {
            return;
        }
        let with = |head: &Head| -> BTreeSet<RevId> {
            head.doc.merged.iter().copied().chain([head.id]).collect()
        };
        let (mut doc, mut past) = (first.doc.clone(), with(first));
        let (mut by, mut complete) = (self.name_of(first.signer), true);
        for head in others {
            let common = past.intersection(&head.doc.merged).max().copied();
            let base = match common {
                Some(id) => self.revision(store, id).await.ok(),
                None => None,
            };
            complete &= base.is_some();
            let name = self.name_of(head.signer);
            let (low, high) = (
                Side { doc: &doc, by: &by },
                Side {
                    doc: &head.doc,
                    by: &name,
                },
            );
            doc = merge(base.as_ref().map(|(_, doc)| doc), low, high);
            past.extend(with(head));
            by = name;
        }
        self.joined = Some(Joined { of, complete, doc });
    }

    /// An earlier revision with the name of who saved it. Only one the newest
    /// revisions name: their signature covers the hash of the file.
    pub async fn revision<S: Store>(&self, store: &S, id: RevId) -> Result<(String, TeamDoc)> {
        if !self.past().contains(&id) {
            return Err(TeamError::Gone);
        }
        let file = store.read(&Place::List, &id.file_name()).await?;
        if RevId::of(id.rev, &file) != id {
            return Err(TeamError::NotAFile);
        }
        let opened = open(Kind::List, self.id, &self.key, &file)?;
        let doc = TeamDoc::from_json(&opened.content)?;
        Ok((self.name_of(opened.signer), doc))
    }

    /// The last `count` revisions that are still in the store, the newest
    /// first.
    pub async fn history<S: Store>(&self, store: &S, count: usize) -> Result<Vec<Past>> {
        let there = store.list(&Place::List).await?;
        let there: BTreeSet<RevId> = there
            .iter()
            .filter_map(|entry| RevId::parse(&entry.name))
            .collect();
        let ids = self.past().into_iter().rev();
        let ids = ids.filter(|id| there.contains(id));
        let mut out: Vec<Past> = Vec::new();
        for id in ids.take(count) {
            // One damaged file must not hide the others.
            if let Ok((by, doc)) = self.revision(store, id).await {
                out.push(Past { id, by, doc });
            }
        }
        Ok(out)
    }

    /// Make an administrator a member. Nobody can do that to themselves: the
    /// revision that does it would not count any more.
    pub fn remove_admin(
        &self,
        me: &Keys,
        key: PublicKey,
        now: i64,
    ) -> Result<(String, Vec<u8>, Self, ())> {
        self.edit(me, now, |doc| {
            let name = self.roster.name_of(key).ok_or(TeamError::Gone)?;
            let (name, since) = (name.to_owned(), now);
            doc.members.entry(key).or_insert(Member { name, since });
            doc.roster.remove(self.id, key, &me.sign)
        })
    }

    /// Remove somebody, whatever they were.
    pub fn remove_person(
        &self,
        me: &Keys,
        key: PublicKey,
        now: i64,
    ) -> Result<(String, Vec<u8>, Self, ())> {
        self.edit(me, now, |doc| {
            doc.members.remove(&key);
            doc.roster.remove(self.id, key, &me.sign)
        })
    }

    /// Make a member an administrator.
    pub fn add_admin(
        &self,
        me: &Keys,
        key: PublicKey,
        now: i64,
    ) -> Result<(String, Vec<u8>, Self, ())> {
        self.edit(me, now, |doc| {
            let member = doc.members.get(&key).ok_or(TeamError::Gone)?;
            let name = member.name.clone();
            doc.roster.add(self.id, key, &name, &me.sign)
        })
    }

    /// Make a spare key an administrator, see [`crate::spare`].
    pub fn add_spare(
        &self,
        me: &Keys,
        spare: &Spare,
        now: i64,
    ) -> Result<(String, Vec<u8>, Self, ())> {
        let key = spare.keys.public();
        self.edit(me, now, |doc| {
            doc.cards.insert(key, spare.keys.card()?);
            doc.roster.add(self.id, key, &spare.name, &me.sign)
        })
    }

    /// Make `me` an administrator with a spare key. The key signs only this one
    /// revision and stays in the list for the next time.
    pub fn take_over(
        &self,
        spare: &Keys,
        me: &Keys,
        name: &str,
        now: i64,
    ) -> Result<(String, Vec<u8>, Self, ())> {
        if !self.is_admin(spare.public()) {
            return Err(TeamError::SpareGone);
        }
        self.edit(spare, now, |doc| {
            doc.cards.insert(me.public(), me.card()?);
            doc.roster
                .add(self.id, me.public(), &person(name), &spare.sign)
        })
    }
}

/// An earlier revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Past {
    /// Its name.
    pub id: RevId,
    /// Who saved it.
    pub by: String,
    /// Its content.
    pub doc: TeamDoc,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::FORMAT;
    use crate::store::MemoryStore;
    use crate::{Edit, Invite, Received, TeamNode, TeamNodeKind, Wish};
    use rustremote_core::Settings;

    fn host(name: &str) -> TeamNode {
        TeamNode {
            parent: None,
            order: 1,
            name: name.into(),
            kind: TeamNodeKind::Host {
                host: "192.0.2.1".into(),
                port: None,
                description: None,
            },
            settings: Settings::default(),
            login: None,
            icon: None,
            tags: Vec::new(),
        }
    }

    struct Team {
        store: MemoryStore,
        admin: Keys,
        list: TeamList,
    }

    impl Team {
        async fn new() -> Self {
            let admin = Keys::generate();
            let place = Location::Folder { path: "/x".into() };
            let (list, name, file) = TeamList::found("Net", "A", &admin, place, 1, |doc| {
                doc.nodes.insert(Uuid::new_v4(), host("one"));
                Ok(())
            })
            .unwrap();
            let store = MemoryStore::default();
            store.add(&Place::List, &name, &file).await.unwrap();
            Self { store, admin, list }
        }

        fn member(&self) -> TeamList {
            TeamList::invited(Invite::to(&self.list).unwrap(), self.list.location.clone())
        }

        async fn save(&mut self, signer: &Keys, change: impl FnOnce(&mut TeamDoc)) -> RevId {
            let mut doc = self.list.doc().unwrap().clone();
            change(&mut doc);
            let (name, file, head) = self.list.seal(doc, signer, 2).unwrap();
            self.store.add(&Place::List, &name, &file).await.unwrap();
            let id = head.id;
            self.list.roster = head.doc.roster.clone();
            self.list.heads = vec![head];
            id
        }
    }

    impl Team {
        /// Save a change the way the program does.
        async fn edit(&self, list: &mut TeamList, signer: &Keys, name: &str) -> RevId {
            let change = |doc: &mut TeamDoc| {
                doc.nodes.insert(Uuid::new_v4(), host(name));
                Ok(())
            };
            let (file_name, file, next, ()) = list.edit(signer, 5, change).unwrap();
            let place = Place::List;
            self.store.add(&place, &file_name, &file).await.unwrap();
            *list = next;
            list.heads[0].id
        }
    }

    /// Put the file of a change into the store and return the list after it.
    async fn stored<T>(
        team: &Team,
        made: Result<(String, Vec<u8>, TeamList, T)>,
        place: Place,
    ) -> TeamList {
        let (name, file, list, _) = made.unwrap();
        team.store.add(&place, &name, &file).await.unwrap();
        list
    }

    fn names(list: &TeamList) -> Vec<String> {
        let nodes = list.doc().map(|doc| doc.nodes.values());
        let mut names: Vec<_> = nodes
            .into_iter()
            .flatten()
            .map(|n| n.name.clone())
            .collect();
        names.sort();
        names
    }

    #[tokio::test]
    async fn a_member_gets_the_list_and_its_changes() {
        let mut team = Team::new().await;
        let mut member = team.member();
        assert!(member.doc().is_none());
        assert_eq!(member.name(), "Net");
        let first = member.refresh(&team.store, 10).await.unwrap();
        assert!(first.changed);
        assert_eq!(names(&member), ["one"]);
        assert!(!member.refresh(&team.store, 11).await.unwrap().changed);
        assert_eq!(member.synced_at, Some(11));

        let admin = team.admin.clone();
        team.save(&admin, |doc| {
            doc.nodes.insert(Uuid::new_v4(), host("two"));
        })
        .await;
        assert!(member.refresh(&team.store, 12).await.unwrap().changed);
        assert_eq!(names(&member), ["one", "two"]);
    }

    #[tokio::test]
    async fn an_older_list_does_not_come_back() {
        let mut team = Team::new().await;
        let old = team.store.names();
        let admin = team.admin.clone();
        let newest = team.save(&admin, |doc| doc.nodes.clear()).await;
        let mut member = team.member();
        member.refresh(&team.store, 1).await.unwrap();
        assert!(names(&member).is_empty());

        // Somebody deletes the newest file: the old one is not news.
        let file = team.store.read(&Place::List, &newest.file_name()).await;
        team.store.delete(&newest.file_name());
        let report = member.refresh(&team.store, 2).await.unwrap();
        assert!(!report.changed);
        assert!(names(&member).is_empty());
        // Nor for a new member: the invitation is younger than the file.
        let mut other = team.member();
        assert!(other.refresh(&team.store, 2).await.is_err());
        assert!(other.doc().is_none());

        // An emptied folder changes nothing either.
        team.store.delete(&old[0]);
        assert!(matches!(
            member.refresh(&team.store, 3).await,
            Err(TeamError::NoList)
        ));
        assert_eq!(member.synced_at, Some(2));
        team.store
            .put(Place::List, &newest.file_name(), file.unwrap());
        assert!(!member.refresh(&team.store, 4).await.unwrap().changed);
    }

    #[tokio::test]
    async fn files_of_others_are_ignored() {
        let mut team = Team::new().await;
        let mut member = team.member();
        member.refresh(&team.store, 1).await.unwrap();

        // A member knows the key of the list, but is no administrator.
        let thief = Keys::generate();
        let good = team.list.clone();
        team.save(&thief, |doc| doc.nodes.clear()).await;
        let report = member.refresh(&team.store, 2).await.unwrap();
        assert_eq!((report.changed, report.refused), (false, 1));
        assert_eq!(names(&member), ["one"]);
        // Not read a second time.
        assert_eq!(member.refresh(&team.store, 3).await.unwrap().refused, 0);

        // With a list of administrators of their own.
        team.list = good.clone();
        let own = Roster::found(team.list.id, "A", &thief.sign);
        team.save(&thief, |doc| doc.roster = own).await;
        assert_eq!(member.refresh(&team.store, 4).await.unwrap().refused, 1);
        team.list = good;
        let mut fresh = team.member();
        fresh.refresh(&team.store, 4).await.unwrap();
        assert_eq!(names(&fresh), ["one"]);

        // Half a file is no reason to complain for ever.
        let admin = team.admin.clone();
        let id = team
            .save(&admin, |doc| {
                doc.nodes.insert(Uuid::new_v4(), host("two"));
            })
            .await;
        let whole = team
            .store
            .read(&Place::List, &id.file_name())
            .await
            .unwrap();
        team.store
            .put(Place::List, &id.file_name(), whole[..50].to_vec());
        let report = member.refresh(&team.store, 5).await.unwrap();
        assert_eq!((report.changed, report.unfinished), (false, 1));
        team.store.put(Place::List, &id.file_name(), whole);
        assert!(member.refresh(&team.store, 6).await.unwrap().changed);
    }

    #[tokio::test]
    async fn a_removed_administrator_is_out() {
        let mut team = Team::new().await;
        let (id, admin, second) = (team.list.id, team.admin.clone(), Keys::generate());
        team.save(&admin, |doc| {
            doc.roster
                .add(id, second.public(), "B", &admin.sign)
                .unwrap();
        })
        .await;
        let with_second = team.list.clone();
        let mut member = team.member();
        member.refresh(&team.store, 1).await.unwrap();
        assert_eq!(member.admins().len(), 2);
        team.save(&second, |doc| {
            doc.nodes.insert(Uuid::new_v4(), host("two"));
        })
        .await;
        member.refresh(&team.store, 2).await.unwrap();
        assert_eq!(names(&member), ["one", "two"]);

        team.save(&admin, |doc| {
            doc.roster.remove(id, second.public(), &admin.sign).unwrap();
        })
        .await;
        member.refresh(&team.store, 3).await.unwrap();
        assert_eq!(member.admins().len(), 1);
        let kept = team.list.clone();

        // The removed one goes on from the state before the removal.
        team.list = with_second;
        for _ in 0..5 {
            team.save(&second, |doc| doc.nodes.clear()).await;
        }
        let report = member.refresh(&team.store, 4).await.unwrap();
        assert_eq!((report.changed, report.refused), (false, 5));
        assert_eq!(names(&member), ["one", "two"]);
        // A new invitation knows about the removal too.
        team.list = kept;
        let mut fresh = team.member();
        fresh.refresh(&team.store, 5).await.unwrap();
        assert_eq!(names(&fresh), ["one", "two"]);
    }

    #[tokio::test]
    async fn the_state_survives_the_vault() {
        let team = Team::new().await;
        let mut member = team.member();
        member.refresh(&team.store, 1).await.unwrap();
        let json = serde_json::to_string(&member).unwrap();
        let back: TeamList = serde_json::from_str(&json).unwrap();
        assert_eq!((back.doc(), back.rev()), (member.doc(), 1));
        assert!(!format!("{back:?}").contains(&serde_json::to_string(&back.key).unwrap()));
    }

    /// A list with two administrators and a member who has read it.
    async fn two_admins() -> (Team, Keys, TeamList, TeamList) {
        let mut team = Team::new().await;
        let (id, admin, second) = (team.list.id, team.admin.clone(), Keys::generate());
        team.save(&admin, |doc| {
            doc.roster
                .add(id, second.public(), "B", &admin.sign)
                .unwrap();
        })
        .await;
        let (mut other, mut member) = (team.member(), team.member());
        other.refresh(&team.store, 1).await.unwrap();
        member.refresh(&team.store, 1).await.unwrap();
        (team, second, other, member)
    }

    #[tokio::test]
    async fn two_saves_at_the_same_time_become_one_list() {
        let (team, second, mut two, mut member) = two_admins().await;
        let (admin, mut one) = (team.admin.clone(), team.list.clone());
        assert!(matches!(
            member.edit(&Keys::generate(), 5, |_| Ok(())),
            Err(TeamError::NotAdmin)
        ));
        team.edit(&mut one, &admin, "from A").await;
        team.edit(&mut two, &second, "from B").await;
        assert_eq!(one.rev(), two.rev());

        let all = ["from A", "from B", "one"];
        assert!(member.refresh(&team.store, 6).await.unwrap().changed);
        assert_eq!(names(&member), all);
        assert!(!member.refresh(&team.store, 7).await.unwrap().changed);
        for list in [&mut one, &mut two] {
            list.refresh(&team.store, 6).await.unwrap();
            assert_eq!(names(list), all);
        }
        assert_eq!(one.doc(), member.doc());
        assert_eq!(two.doc(), member.doc());

        // The next save contains both.
        team.edit(&mut one, &admin, "later").await;
        member.refresh(&team.store, 8).await.unwrap();
        assert_eq!(member.heads.len(), 1);
        assert_eq!(names(&member), ["from A", "from B", "later", "one"]);
        let past = member.history(&team.store, 3).await.unwrap();
        let by: Vec<&str> = past.iter().map(|past| past.by.as_str()).collect();
        assert_eq!((past.len(), by[0]), (3, "A"));
        assert!(by[1..].contains(&"B") && by[1..].contains(&"A"));
        // A list goes through the vault with everything it knows.
        two.refresh(&team.store, 8).await.unwrap();
        let back: TeamList = serde_json::from_str(&serde_json::to_string(&two).unwrap()).unwrap();
        assert_eq!(back.doc(), two.doc());
    }

    #[tokio::test]
    async fn the_same_host_asks_and_the_common_revision_is_read_later() {
        let (team, second, mut two, mut member) = two_admins().await;
        let (admin, mut one) = (team.admin.clone(), team.list.clone());
        let id = *one.doc().unwrap().nodes.keys().next().unwrap();
        let rename = |name: &'static str| {
            move |doc: &mut TeamDoc| {
                doc.rename(id, name);
                Ok(())
            }
        };
        let common = one.heads[0].id.file_name();
        let base = team.store.read(&Place::List, &common).await.unwrap();
        one = stored(&team, one.edit(&admin, 5, rename("A")), Place::List).await;
        // Moving counts as well as the other's new name.
        let moved = two.edit(&second, 5, |doc| {
            let folder = doc.folder("F", None);
            doc.relocate(&[id], Some(folder), None)
        });
        stored(&team, moved, Place::List).await;
        team.store.delete(&common);
        member.refresh(&team.store, 6).await.unwrap();
        assert!(member
            .joined
            .as_ref()
            .is_some_and(|joined| !joined.complete));
        assert_eq!(member.doc().unwrap().conflicts.len(), 1);
        team.store.put(Place::List, &common, base);
        member.refresh(&team.store, 6).await.unwrap();
        let doc = member.doc().unwrap();
        assert!(doc.conflicts.is_empty() && doc.nodes[&id].parent.is_some());
        assert_eq!(doc.nodes[&id].name, "A");

        one.refresh(&team.store, 6).await.unwrap();
        two = one.clone();
        one = stored(&team, one.edit(&admin, 7, rename("A2")), Place::List).await;
        two = stored(&team, two.edit(&second, 7, rename("B2")), Place::List).await;
        one.refresh(&team.store, 8).await.unwrap();
        two.refresh(&team.store, 8).await.unwrap();
        assert_eq!(one.doc(), two.doc());
        let doc = one.doc().unwrap();
        let conflict = &doc.conflicts[&id];
        let mut both = [
            &*doc.nodes[&id].name,
            &*conflict.other.as_ref().unwrap().name,
        ];
        both.sort_unstable();
        assert_eq!(both, ["A2", "B2"]);
        // The question stays when something else is saved.
        team.edit(&mut one, &admin, "x").await;
        assert_eq!(one.doc().unwrap().conflicts.len(), 1);
    }

    #[tokio::test]
    async fn members_ask_and_administrators_answer() {
        let (team, _, _, mut member) = two_admins().await;
        let (admin, mut list) = (team.admin.clone(), team.list.clone());
        let me = Keys::generate();
        let send = |member: &TeamList, wish: Wish, now: i64| {
            let (name, file, next) = member.ask(&me, wish, now).unwrap();
            team.store.put(Place::From("mehmet".into()), &name, file);
            next
        };
        // Nobody knows them yet: only the request to join counts.
        let id = *member.doc().unwrap().nodes.keys().next().unwrap();
        let before = member.doc().unwrap().nodes[&id].clone();
        let mut node = before.clone();
        node.name = "proposed".into();
        let edit = Edit {
            id,
            before: Some(before),
            after: Some(node),
        };
        let propose = || Wish::Propose {
            note: "why".into(),
            edits: vec![edit.clone()],
        };
        let day = 24 * 60 * 60;
        member = send(&member, propose(), 100 * day);
        let join = Wish::Join {
            card: Some(me.card().unwrap()),
            name: " Mehmet\n".into(),
        };
        member = send(&member, join, 100 * day + 1);
        // Garbage, somebody else's list, and a file under another name.
        let from = || Place::From("mehmet".into());
        let time = 100 * day as u64;
        let bad = RevId::of(time, b"bad").request_name();
        team.store.put(from(), &bad, b"bad".to_vec());
        team.store
            .put(from(), &RevId::of(time, b"x").request_name(), b"y".to_vec());
        team.store.put(from(), "notes.txt", b"hello".to_vec());
        // Somebody with the key for passwords of another person. The program
        // does not even send that.
        let wrong = Wish::Join {
            name: "Veli".into(),
            card: Some(me.card().unwrap()),
        };
        let (veli, at) = (Keys::generate(), 100 * day + 2);
        assert!(member.ask(&veli, wrong.clone(), at).is_err());
        let request = crate::Request {
            needs: FORMAT,
            at,
            wish: wrong,
        };
        let json = serde_json::to_vec(&request).unwrap();
        let (rev, key) = (at as u64, &member.key);
        let file = seal(Kind::Request, member.id, rev, key, &veli.sign, &json).unwrap();
        let name = RevId::of(rev, &file).request_name();
        team.store.put(from(), &name, file);

        list.read_requests(&team.store, 100 * day + 5)
            .await
            .unwrap();
        assert_eq!(list.requests.inbox.len(), 2);
        let (ask, received) = list.open_requests()[0];
        assert_eq!(list.open_requests().len(), 1);
        assert!(matches!(&received.request.wish, Wish::Join { name, .. } if name == "Mehmet"));
        assert_eq!(received.from, me.public());
        let received = received.clone();
        let answer = |list: &TeamList, ask, received: &Received, ok, now| {
            list.edit(&admin, now, |doc| doc.answer(ask, received, ok, "A", now))
        };
        let made = answer(&list, ask, &received, true, 100 * day + 6);
        list = stored(&team, made, Place::List).await;

        // Now the proposal counts too.
        let (ask, received) = list.open_requests()[0];
        let received = received.clone();
        let made = answer(&list, ask, &received, true, 100 * day + 7);
        list = stored(&team, made, Place::List).await;
        assert_eq!(names(&list), ["proposed"]);
        assert!(list.open_requests().is_empty());
        assert!(answer(&list, ask, &received, true, 100 * day + 7).is_err());
        // The same request again under another name is no new one.
        let again = RevId {
            hash: [7; 16],
            ..ask
        };
        let file = team.store.read(&from(), &ask.request_name()).await.unwrap();
        team.store.put(from(), &again.request_name(), file);
        // Still in the folder, but not asked again.
        list.read_requests(&team.store, 100 * day + 8)
            .await
            .unwrap();
        assert!(list.requests.inbox.is_empty());
        member.refresh(&team.store, 100 * day + 8).await.unwrap();
        let doc = member.doc().unwrap();
        assert!(member.requests.sent.keys().all(|id| doc.decided[id].ok));
        assert_eq!(doc.members[&me.public()].name, "Mehmet");

        // Too old, or from the future.
        for at in [10 * day, 200 * day] {
            member = send(&member, propose(), at);
        }
        list.read_requests(&team.store, 101 * day).await.unwrap();
        assert!(list.requests.inbox.is_empty());
    }

    #[tokio::test]
    async fn members_become_administrators_and_back() {
        let (team, second, mut two, mut member) = two_admins().await;
        let (admin, list) = (team.admin.clone(), team.list.clone());
        let me = Keys::generate();
        assert!(list.add_admin(&admin, me.public(), 5).is_err());
        let made = list.edit(&admin, 5, |doc| {
            let name = "Mehmet".into();
            doc.members.insert(me.public(), Member { name, since: 5 });
            Ok(())
        });
        let list = stored(&team, made, Place::List).await;
        let mut list = stored(&team, list.add_admin(&admin, me.public(), 6), Place::List).await;
        member.refresh(&team.store, 7).await.unwrap();
        assert!(member.is_admin(me.public()));
        team.edit(&mut member, &me, "by Mehmet").await;
        list.refresh(&team.store, 8).await.unwrap();
        assert_eq!(names(&list), ["by Mehmet", "one"]);

        // What is known about the administrators does not get shorter.
        let mut older = list.clone();
        older.heads[0].doc.roster = team.list.roster.clone();
        let (_, _, older, ()) = older.edit(&admin, 9, |_| Ok(())).unwrap();
        assert_eq!(older.roster, list.roster);

        // Nobody can take the right from themselves.
        assert!(list.remove_admin(&admin, admin.public(), 9).is_err());
        list = stored(
            &team,
            list.remove_admin(&admin, me.public(), 9),
            Place::List,
        )
        .await;
        assert!(member.is_admin(me.public()));
        team.edit(&mut member, &me, "too late").await;
        two.refresh(&team.store, 10).await.unwrap();
        list.refresh(&team.store, 10).await.unwrap();
        for list in [&list, &two] {
            assert_eq!(names(list), ["by Mehmet", "one"]);
            assert_eq!(list.admins().len(), 2);
        }
        member.refresh(&team.store, 11).await.unwrap();
        assert!(!member.is_admin(me.public()));
        assert_eq!(names(&member), ["by Mehmet", "one"]);
        assert!(two.is_admin(second.public()));
        // Still a member, until that is taken away too.
        assert_eq!(list.doc().unwrap().members[&me.public()].since, 5);
        let made = list.remove_admin(&admin, second.public(), 12);
        list = stored(&team, made, Place::List).await;
        assert_eq!(list.doc().unwrap().members[&second.public()].name, "B");
        assert!(!list.is_admin(second.public()));
        for key in [me.public(), second.public()] {
            list = stored(&team, list.remove_person(&admin, key, 13), Place::List).await;
        }
        assert!(list.doc().unwrap().members.is_empty());
        assert!(list.remove_person(&admin, admin.public(), 14).is_err());
    }

    #[tokio::test]
    async fn a_list_asks_for_the_lowest_format_that_is_enough() {
        use rustremote_core::{protocol::SshAlgorithms, Inheritable};
        let (team, _, _, member) = two_admins().await;
        let (admin, list) = (team.admin.clone(), team.list.clone());
        let needs = |list: &TeamList| list.doc().unwrap().needs;
        assert_eq!(needs(&list), 2);
        let id = *list.doc().unwrap().nodes.keys().next().unwrap();
        let choose = |choice: Inheritable<SshAlgorithms>| {
            move |doc: &mut TeamDoc| {
                doc.nodes.get_mut(&id).unwrap().settings.ssh_algorithms = choice;
                Ok(())
            }
        };
        let strict = Inheritable::Value(SshAlgorithms::ModernOnly);
        let list = list.edit(&admin, 5, choose(strict.clone())).unwrap().2;
        assert_eq!(needs(&list), 3);
        // It could come back from the trash.
        let gone = list.edit(&admin, 6, |doc| {
            doc.delete(id, "A", 6);
            Ok(())
        });
        assert_eq!(needs(&gone.unwrap().2), 3);
        let list = list
            .edit(&admin, 7, choose(Inheritable::Inherit))
            .unwrap()
            .2;
        assert_eq!(needs(&list), 2);

        // An administrator with an older version can read every other request.
        let me = Keys::generate();
        let asked = |wish| {
            let (_, _, list) = member.ask(&me, wish, 5).unwrap();
            list.requests.sent.values().next().unwrap().needs
        };
        let name = "Mehmet".to_owned();
        assert_eq!(asked(Wish::Join { name, card: None }), 2);
        let before = member.doc().unwrap().nodes[&id].clone();
        let mut after = before.clone();
        after.name = "b".into();
        let propose = |after: &TeamNode| Wish::Propose {
            note: String::new(),
            edits: vec![Edit {
                id,
                before: Some(before.clone()),
                after: Some(after.clone()),
            }],
        };
        assert_eq!(asked(propose(&after)), 2);
        after.settings.ssh_algorithms = strict;
        assert_eq!(asked(propose(&after)), 3);
    }

    #[tokio::test]
    async fn only_revisions_of_the_list_are_shown_as_its_past() {
        let (team, _, _, member) = two_admins().await;
        let thief = Keys::generate();
        let mut forged = member.clone();
        let key = member.key.clone();
        forged.roster = Roster::found(member.id, "A", &thief.sign);
        forged.heads[0].doc.roster = forged.roster.clone();
        let doc = forged.heads[0].doc.clone();
        let (name, file, head) = forged.seal(doc, &thief, 5).unwrap();
        team.store.add(&Place::List, &name, &file).await.unwrap();
        assert!(matches!(
            member.revision(&team.store, head.id).await,
            Err(TeamError::Gone)
        ));
        let past = member.history(&team.store, 10).await.unwrap();
        assert_eq!(past.len(), 2);
        assert!(past.iter().all(|past| past.id != head.id));
        assert_eq!(member.key, key);
    }

    /// A list with a shared login that Mehmet may use, and his copy of it.
    async fn with_password() -> (Team, TeamList, Keys, TeamList, Uuid) {
        let team = Team::new().await;
        let (admin, me) = (team.admin.clone(), Keys::generate());
        let (group, login) = (Uuid::new_v4(), Uuid::new_v4());
        let made = team.list.edit(&admin, DAY, |doc| {
            let join = Wish::Join {
                name: "Mehmet".into(),
                card: Some(me.card().unwrap()),
            };
            let request = crate::Request {
                needs: FORMAT,
                at: 1,
                wish: join,
            };
            let from = me.public();
            let id = RevId::of(1, b"join");
            doc.answer(id, &Received { from, request }, true, "A", 1)?;
            doc.put_group(group, "iDRAC")?;
            let form = crate::SharedForm {
                group,
                name: "root".into(),
                username: "root".into(),
                password: Some(rustremote_crypto::SecretString::new("calvin")),
            };
            doc.put_shared(team.list.id, &admin, login, form, "A", 1)?;
            doc.set_groups(from, &[group].into())
        });
        let list = stored(&team, made, Place::List).await;
        let mut member = team.member();
        member.refresh(&team.store, DAY).await.unwrap();
        (team, list, me, member, login)
    }

    fn password(list: &TeamList, who: &Keys, login: Uuid) -> Option<String> {
        let found = list.doc().unwrap().open_shared(list.id, who, login);
        found.ok().map(|password| password.expose().to_owned())
    }

    #[tokio::test]
    async fn shared_passwords_reach_the_group_until_somebody_leaves() {
        let (team, list, me, mut member, login) = with_password().await;
        assert_eq!(password(&member, &me, login).as_deref(), Some("calvin"));
        assert_eq!(password(&member, &Keys::generate(), login), None);
        // An invitation alone opens the list, but no password.
        assert_eq!(member.doc().unwrap().shared.len(), 1);

        let made = list.remove_person(&team.admin, me.public(), 2 * DAY);
        let list = stored(&team, made, Place::List).await;
        assert_eq!(
            password(&list, &team.admin, login).as_deref(),
            Some("calvin")
        );
        assert_eq!(list.doc().unwrap().known_by(me.public()), [login]);
        member.refresh(&team.store, 2 * DAY).await.unwrap();
        assert_eq!(password(&member, &me, login), None);
    }

    /// A list with a shared login, a spare key for it and a member's copy.
    async fn with_spare() -> (Team, TeamList, Spare, TeamList, Uuid) {
        let (team, list, _, member, login) = with_password().await;
        let spare = Spare::of(&list, "Spare key (A)").unwrap();
        let made = list.add_spare(&team.admin, &spare, DAY);
        let list = stored(&team, made, Place::List).await;
        (team, list, spare, member, login)
    }

    #[tokio::test]
    async fn a_spare_key_makes_another_computer_the_administrator() {
        let (team, _, spare, mut member, login) = with_spare().await;
        // Nobody but the administrator can add one.
        let stranger = Keys::generate();
        assert!(member.add_spare(&stranger, &spare, DAY).is_err());

        // The computer of the only administrator is gone. All there is on the
        // new one is the content of the file.
        let me = Keys::generate();
        let place = Location::Folder { path: "/y".into() };
        let mut list = TeamList::invited(spare.invite.clone(), place);
        list.refresh(&team.store, 2 * DAY).await.unwrap();
        assert!(!list.is_admin(me.public()));
        let made = list.take_over(&spare.keys, &me, "Ahmet", 2 * DAY);
        let mut list = stored(&team, made, Place::List).await;
        assert!(list.is_admin(me.public()));
        assert_eq!(password(&list, &me, login).as_deref(), Some("calvin"));
        assert!(!list.doc().unwrap().unfit(list.id));

        // The others accept it, and what it does from then on.
        team.edit(&mut list, &me, "by the new computer").await;
        member.refresh(&team.store, 3 * DAY).await.unwrap();
        assert_eq!(names(&member), ["by the new computer", "one"]);
        let admins = member.admins();
        let who: Vec<_> = admins.iter().map(|a| (&*a.name, a.is_spare())).collect();
        assert_eq!(who[0], ("A", false));
        assert_eq!(who[2], ("Ahmet", false));
        assert!(who[1].1 && who[1].0.ends_with("Spare key (A)"));
        // Whoever made it could have kept the file: said when they go.
        assert_eq!(member.spares_of(team.admin.public()), [admins[1].clone()]);
        assert_eq!(member.spares_of(spare.keys.public()), []);

        // It can do without the lost computer, and the spare key stays good.
        let made = list.remove_person(&me, team.admin.public(), 4 * DAY);
        let list = stored(&team, made, Place::List).await;
        assert!(!list.is_admin(team.admin.public()));
        assert!(list.is_admin(spare.keys.public()));
        assert_eq!(
            password(&list, &spare.keys, login).as_deref(),
            Some("calvin")
        );
    }

    #[tokio::test]
    async fn a_removed_spare_key_is_worth_nothing() {
        let (team, list, spare, mut member, login) = with_spare().await;
        member.refresh(&team.store, 2 * DAY).await.unwrap();
        let place = Location::Folder { path: "/y".into() };
        let mut before = TeamList::invited(spare.invite.clone(), place.clone());
        before.refresh(&team.store, 2 * DAY).await.unwrap();

        let made = list.remove_person(&team.admin, spare.keys.public(), 2 * DAY);
        let list = stored(&team, made, Place::List).await;
        assert_eq!(password(&list, &spare.keys, login), None);
        assert_eq!(list.doc().unwrap().known_by(spare.keys.public()), [login]);
        member.refresh(&team.store, 3 * DAY).await.unwrap();

        let me = Keys::generate();
        let mut found = TeamList::invited(spare.invite.clone(), place);
        found.refresh(&team.store, 3 * DAY).await.unwrap();
        assert!(matches!(
            found.take_over(&spare.keys, &me, "X", 3 * DAY),
            Err(TeamError::SpareGone)
        ));
        // Somebody who does not look at the list first is refused by the others.
        let made = before.take_over(&spare.keys, &me, "X", 3 * DAY);
        stored(&team, made, Place::List).await;
        let report = member.refresh(&team.store, 4 * DAY).await.unwrap();
        assert_eq!((report.changed, report.refused), (false, 1));
        assert!(!member.is_admin(me.public()));
    }

    #[tokio::test]
    async fn nobody_passes_for_a_spare_key() {
        let name = "\u{1f511} Spare key";
        let (team, me) = (Team::new().await, Keys::generate());
        let (admin, list) = (team.admin.clone(), &team.list);
        let made = list.edit(&admin, 5, |doc| {
            let member = Member {
                name: name.into(),
                since: 5,
            };
            doc.members.insert(me.public(), member);
            Ok(())
        });
        let list = stored(&team, made, Place::List).await;
        assert_eq!(list.doc().unwrap().members[&me.public()].name, "Spare key");
        let made = list.add_admin(&admin, me.public(), 6);
        let list = stored(&team, made, Place::List).await;
        assert!(list.is_admin(me.public()));

        let spare = Spare::of(&list, "Spare key").unwrap();
        let made = list.add_spare(&admin, &spare, 7);
        let list = stored(&team, made, Place::List).await;
        let other = Keys::generate();
        let made = list.take_over(&spare.keys, &other, name, 8);
        let list = stored(&team, made, Place::List).await;
        let place = list.location.clone();
        let (founded, _, _) = TeamList::found("N", name, &admin, place, 1, |_| Ok(())).unwrap();
        for admin in list.admins().iter().chain(&founded.admins()) {
            assert_eq!(admin.is_spare(), admin.key == spare.keys.public());
        }
    }

    #[tokio::test]
    async fn passwords_go_when_the_store_was_not_seen_for_long() {
        let (team, list, me, mut member, login) = with_password().await;
        let (who, admin) = (me.public(), team.admin.public());
        // Last look on day 1, 30 days unless the list says otherwise.
        assert!(!member.shut_out(who, 31 * DAY - 1));
        assert!(member.shut_out(who, 31 * DAY));
        // A clock that is put back does not help either.
        assert!(member.shut_out(who, -1));
        assert!(!member.shut_out(who, 0));
        assert!(!list.shut_out(admin, 100 * DAY));

        assert!(member.strip());
        assert!(!member.strip());
        // With the clock put back they are still gone, and that is the reason.
        assert!(member.shut_out(who, DAY));
        assert_eq!(password(&member, &me, login), None);
        assert_eq!(names(&member), ["one"]);
        assert!(!format!("{:?}", member.heads).contains("Blob(80"));
        // The file of the newest revision is away: it stays like that.
        let name = member.heads[0].id.file_name();
        let file = team.store.read(&Place::List, &name).await.unwrap();
        team.store.delete(&name);
        member.refresh(&team.store, 32 * DAY).await.unwrap();
        assert_eq!(password(&member, &me, login), None);
        team.store.put(Place::List, &name, file);
        member.refresh(&team.store, 32 * DAY).await.unwrap();
        assert_eq!(password(&member, &me, login).as_deref(), Some("calvin"));
        assert!(!member.stripped && !member.shut_out(who, 32 * DAY));

        // Nobody saves a list without the passwords.
        let mut empty = list.clone();
        assert!(empty.strip());
        assert!(empty.edit(&team.admin, 32 * DAY, |_| Ok(())).is_err());
        let made = list.edit(&team.admin, 32 * DAY, |doc| {
            doc.policy.offline_days = 0;
            Ok(())
        });
        assert!(!made.unwrap().2.shut_out(who, 100 * DAY));
    }

    #[tokio::test]
    async fn both_sides_of_a_double_save_come_back() {
        let (team, list, me, mut member, login) = with_password().await;
        for name in ["x", "y"] {
            team.edit(&mut list.clone(), &team.admin, name).await;
        }
        member.refresh(&team.store, DAY).await.unwrap();
        assert_eq!(member.heads.len(), 2);
        assert!(member.strip());
        assert_eq!(names(&member), ["one", "x", "y"]);
        assert_eq!(password(&member, &me, login), None);
        member.refresh(&team.store, DAY).await.unwrap();
        assert_eq!(password(&member, &me, login).as_deref(), Some("calvin"));
        assert_eq!(names(&member), ["one", "x", "y"]);
    }

    #[tokio::test]
    async fn reports_name_who_opened_what() {
        let (team, list, me, member, _) = with_password().await;
        let used = |name: &str, at: i64| crate::Use {
            node: Uuid::nil(),
            name: name.into(),
            at,
        };
        let from = || Place::From("mehmet".into());
        let send = |who: &Keys, uses: Vec<crate::Use>, now: i64| {
            let (name, file) = member.report(who, uses, now).unwrap();
            team.store.put(from(), &name, file);
        };
        send(&me, vec![used("old", 5), used("a", 10), used("b", 30)], 31);
        send(&team.admin, vec![used("c", 20)], 32);
        // Not a member, or not a report at all.
        send(&Keys::generate(), vec![used("x", 20)], 33);
        let bad = RevId::of(34, b"bad").usage_name();
        team.store.put(from(), &bad, b"bad".to_vec());
        let (found, more) = list.read_reports(&team.store, 10, 10).await.unwrap();
        let shown: Vec<_> = found.iter().map(|(who, u)| (*who, &*u.name)).collect();
        let (me, admin) = (me.public(), team.admin.public());
        assert_eq!(shown, [(me, "b"), (admin, "c"), (me, "a")]);
        assert!(!more);
        let (found, more) = list.read_reports(&team.store, 10, 3).await.unwrap();
        assert_eq!((found.len(), more), (1, true));
        // Reports are no requests.
        let mut list = list;
        list.read_requests(&team.store, 40).await.unwrap();
        assert!(list.requests.inbox.is_empty());
    }
}
