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

use crate::doc::{TeamDoc, FORMAT};
use crate::error::{Result, TeamError};
use crate::keys::{PublicKey, SecretKey, SigningSeed};
use crate::record::{open, seal, Kind, RevId};
use crate::roster::{Admin, Roster, RosterPin};
use crate::store::{Place, Store};

/// How many revisions back a revision names what it contains. A save that was
/// kept from the others for longer is not merged any more.
const WINDOW: u64 = 200;
/// Files that were looked at and refused; they are not read again.
const MAX_REFUSED: usize = 1000;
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
    /// Files refused for good.
    #[serde(default)]
    refused: BTreeSet<RevId>,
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
        signer: &SigningSeed,
        location: Location,
        now: i64,
        fill: impl FnOnce(&mut TeamDoc) -> Result<()>,
    ) -> Result<(Self, String, Vec<u8>)> {
        let id = Uuid::new_v4();
        let roster = Roster::found(id, admin, signer);
        let mut list = Self {
            id,
            invited_as: name.to_owned(),
            key: SecretKey::generate(),
            location,
            pin: roster.pin(id),
            roster: roster.clone(),
            min_rev: 0,
            heads: Vec::new(),
            refused: BTreeSet::new(),
            synced_at: Some(now),
        };
        let mut doc = TeamDoc {
            name: name.to_owned(),
            roster,
            ..TeamDoc::default()
        };
        fill(&mut doc)?;
        let (file_name, file, head) = list.seal(doc, signer, now)?;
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
            refused: BTreeSet::new(),
            synced_at: None,
        }
    }

    /// The content that counts, `None` before the first look at the store.
    pub fn doc(&self) -> Option<&TeamDoc> {
        self.heads.iter().max_by_key(|head| head.id).map(|h| &h.doc)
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

    /// Whether the owner of `key` is an administrator.
    pub fn is_admin(&self, key: PublicKey) -> bool {
        self.admins().iter().any(|admin| admin.key == key)
    }

    /// Sign and encrypt `doc` as the revision after everything known.
    fn seal(
        &self,
        mut doc: TeamDoc,
        signer: &SigningSeed,
        now: i64,
    ) -> Result<(String, Vec<u8>, Head)> {
        let rev = self
            .rev()
            .checked_add(1)
            .ok_or_else(|| TeamError::BadContent("revision".into()))?;
        doc.needs = FORMAT;
        doc.saved_at = now;
        doc.merged = self
            .heads
            .iter()
            .flat_map(|head| head.doc.merged.iter().copied().chain([head.id]))
            .filter(|id| id.rev + WINDOW >= rev)
            .collect();
        doc.nodes.values_mut().for_each(crate::TeamNode::clean);
        doc.check()?;
        let json = Zeroizing::new(serde_json::to_vec(&doc)?);
        let file = seal(Kind::List, self.id, rev, &self.key, signer, &json)?;
        let id = RevId::of(rev, &file);
        let head = Head {
            id,
            signer: signer.public(),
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
        let before = self.heads.clone();
        let mut next = self.clone();
        let mut found: BTreeMap<RevId, Head> =
            before.iter().map(|head| (head.id, head.clone())).collect();
        let mut contained: BTreeSet<RevId> = before
            .iter()
            .flat_map(|head| head.doc.merged.iter().copied())
            .collect();
        let (mut reads, mut problem) = (0, None);
        for id in names.into_iter().rev() {
            let newest = found.keys().next_back().map_or(0, |id| id.rev);
            if id.rev < next.min_rev || id.rev.saturating_add(WINDOW) < newest {
                break;
            }
            if found.contains_key(&id) || contained.contains(&id) || next.refused.contains(&id) {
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
        report.changed = next.heads != before;
        next.synced_at = Some(now);
        *self = next;
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::MemoryStore;
    use crate::{Invite, TeamNode, TeamNodeKind};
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
        admin: SigningSeed,
        list: TeamList,
    }

    impl Team {
        async fn new() -> Self {
            let admin = SigningSeed::generate();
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

        async fn save(&mut self, signer: &SigningSeed, change: impl FnOnce(&mut TeamDoc)) -> RevId {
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
        let thief = SigningSeed::generate();
        let good = team.list.clone();
        team.save(&thief, |doc| doc.nodes.clear()).await;
        let report = member.refresh(&team.store, 2).await.unwrap();
        assert_eq!((report.changed, report.refused), (false, 1));
        assert_eq!(names(&member), ["one"]);
        // Not read a second time.
        assert_eq!(member.refresh(&team.store, 3).await.unwrap().refused, 0);

        // With a list of administrators of their own.
        team.list = good.clone();
        let own = Roster::found(team.list.id, "A", &thief);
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
        let (id, admin, second) = (team.list.id, team.admin.clone(), SigningSeed::generate());
        team.save(&admin, |doc| {
            doc.roster.add(id, second.public(), "B", &admin).unwrap();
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
            doc.roster.remove(id, second.public(), &admin).unwrap();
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
}
