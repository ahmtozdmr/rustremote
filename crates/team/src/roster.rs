//! Who may change the list: a chain of signed entries.
//!
//! The first entry is the founder. Every later one adds or removes an
//! administrator, is signed by somebody who is administrator at that point and
//! includes the hash of the entry before it. Somebody who knows one place of the
//! chain (from the invitation, or from an earlier look at the list) can check
//! every later one, and notices when a chain does not contain that place.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::error::{Result, TeamError};
use crate::keys::{signature, PublicKey, SigningSeed};
use crate::spare::is_spare;

const CONTEXT: &[u8] = b"rustremote-team/v1/roster\0";
/// More changes than any team makes.
const MAX_ENTRIES: usize = 2000;

/// What an entry does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Change {
    /// The founder; only at the start.
    Found,
    /// A new administrator.
    Add,
    /// Not an administrator any more.
    Remove,
}

/// One change, signed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    change: Change,
    /// Whom it is about.
    key: PublicKey,
    /// Their name, for display.
    name: String,
    /// Who signed it.
    by: PublicKey,
    #[serde(with = "signature")]
    signature: [u8; 64],
}

/// An administrator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Admin {
    /// Key their changes are signed with.
    pub key: PublicKey,
    /// Name for display.
    pub name: String,
}

impl Admin {
    /// Whether it is no person but a spare key, see [`crate::spare`].
    pub fn is_spare(&self) -> bool {
        is_spare(&self.name)
    }
}

/// A place in the chain: how many entries, and the hash of the last of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RosterPin {
    len: usize,
    hash: [u8; 32],
}

/// The whole chain.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Roster(Vec<Entry>);

fn message(team: Uuid, before: &[u8; 32], at: usize, entry: &Entry) -> Vec<u8> {
    let change = match entry.change {
        Change::Found => 0u8,
        Change::Add => 1,
        Change::Remove => 2,
    };
    let mut out = CONTEXT.to_vec();
    out.extend_from_slice(team.as_bytes());
    out.extend_from_slice(&(at as u64).to_be_bytes());
    out.extend_from_slice(before);
    out.push(change);
    out.extend_from_slice(&entry.key.0);
    out.extend_from_slice(&entry.by.0);
    // Last, so that its length needs no field of its own.
    out.extend_from_slice(entry.name.as_bytes());
    out
}

fn hash(message: &[u8]) -> [u8; 32] {
    Sha256::digest(message).into()
}

impl Roster {
    /// The chain of a new list.
    pub fn found(team: Uuid, name: &str, founder: &SigningSeed) -> Self {
        let mut roster = Self::default();
        roster.push(team, Change::Found, founder.public(), name, founder);
        roster
    }

    fn push(&mut self, team: Uuid, change: Change, key: PublicKey, name: &str, by: &SigningSeed) {
        let mut entry = Entry {
            change,
            key,
            name: name.to_owned(),
            by: by.public(),
            signature: [0; 64],
        };
        let before = self.hash_at(team, self.0.len());
        entry.signature = by.sign(&message(team, &before, self.0.len(), &entry));
        self.0.push(entry);
    }

    /// Hash of the first `len` entries.
    fn hash_at(&self, team: Uuid, len: usize) -> [u8; 32] {
        self.0
            .iter()
            .take(len)
            .enumerate()
            .fold([0; 32], |before, (at, entry)| {
                hash(&message(team, &before, at, entry))
            })
    }

    /// The end of the chain.
    pub fn pin(&self, team: Uuid) -> RosterPin {
        RosterPin {
            len: self.0.len(),
            hash: self.hash_at(team, self.0.len()),
        }
    }

    /// Whether the chain goes through `pin`.
    pub fn contains(&self, team: Uuid, pin: &RosterPin) -> bool {
        pin.len <= self.0.len() && self.hash_at(team, pin.len) == pin.hash
    }

    /// Name somebody has or had as administrator.
    pub fn name_of(&self, key: PublicKey) -> Option<&str> {
        let entry = self.0.iter().rev().find(|entry| entry.key == key);
        entry.map(|entry| entry.name.as_str())
    }

    /// Who added somebody, the last time that happened.
    pub(crate) fn added_by(&self, key: PublicKey) -> Option<PublicKey> {
        let mut entries = self.0.iter().rev();
        let entry = entries.find(|entry| entry.key == key && entry.change == Change::Add);
        entry.map(|entry| entry.by)
    }

    /// Number of entries.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether there is no entry at all.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Check every signature and return the administrators at the end.
    pub fn verify(&self, team: Uuid) -> Result<Vec<Admin>> {
        if self.0.len() > MAX_ENTRIES {
            return Err(TeamError::BadContent("roster".into()));
        }
        let mut admins: Vec<Admin> = Vec::new();
        let mut before = [0; 32];
        for (at, entry) in self.0.iter().enumerate() {
            let text = message(team, &before, at, entry);
            let allowed = match (at, entry.change) {
                (0, Change::Found) => entry.key == entry.by,
                (0, _) | (_, Change::Found) => false,
                _ => admins.iter().any(|admin| admin.key == entry.by),
            };
            if !allowed || !entry.by.verifies(&text, &entry.signature) {
                return Err(TeamError::BadSignature);
            }
            let known = admins.iter().position(|admin| admin.key == entry.key);
            match (entry.change, known) {
                (Change::Remove, Some(at)) if admins.len() > 1 => {
                    admins.remove(at);
                }
                (Change::Found | Change::Add, None) => admins.push(Admin {
                    key: entry.key,
                    name: entry.name.clone(),
                }),
                _ => return Err(TeamError::BadContent("roster".into())),
            }
            before = hash(&text);
        }
        if admins.is_empty() {
            return Err(TeamError::BadContent("roster".into()));
        }
        Ok(admins)
    }

    /// Add an administrator.
    pub fn add(&mut self, team: Uuid, key: PublicKey, name: &str, by: &SigningSeed) -> Result<()> {
        let admins = self.verify(team)?;
        if !admins.iter().any(|admin| admin.key == by.public()) {
            return Err(TeamError::NotAdmin);
        }
        if !admins.iter().any(|admin| admin.key == key) {
            self.push(team, Change::Add, key, name, by);
        }
        Ok(())
    }

    /// Remove an administrator; the last one stays.
    pub fn remove(&mut self, team: Uuid, key: PublicKey, by: &SigningSeed) -> Result<()> {
        let admins = self.verify(team)?;
        if !admins.iter().any(|admin| admin.key == by.public()) {
            return Err(TeamError::NotAdmin);
        }
        let Some(gone) = admins.iter().find(|admin| admin.key == key) else {
            return Ok(());
        };
        if admins.len() == 1 {
            return Err(TeamError::LastAdmin);
        }
        self.push(team, Change::Remove, key, &gone.name, by);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_administrators_extend_the_chain() {
        let team = Uuid::new_v4();
        let [a, b, c] = [(); 3].map(|()| SigningSeed::generate());
        let mut roster = Roster::found(team, "A", &a);
        let start = roster.pin(team);
        assert!(matches!(
            roster.add(team, c.public(), "C", &b),
            Err(TeamError::NotAdmin)
        ));
        assert!(matches!(
            roster.remove(team, a.public(), &a),
            Err(TeamError::LastAdmin)
        ));
        roster.add(team, b.public(), "B", &a).unwrap();
        roster.remove(team, a.public(), &b).unwrap();
        let names = |r: &Roster| -> Vec<String> {
            let admins = r.verify(team).unwrap();
            admins.into_iter().map(|admin| admin.name).collect()
        };
        assert_eq!(names(&roster), ["B"]);
        assert!(roster.contains(team, &start));
        assert!(matches!(
            roster.add(team, c.public(), "C", &a),
            Err(TeamError::NotAdmin)
        ));

        // A removed administrator appends without asking.
        let mut forged = roster.clone();
        forged.push(team, Change::Add, c.public(), "C", &a);
        assert!(forged.verify(team).is_err());
        // Or goes back to before the removal: whoever has seen it notices.
        let mut forked = Roster(roster.0[..2].to_vec());
        forked.push(team, Change::Remove, b.public(), "B", &a);
        assert!(forked.verify(team).is_ok());
        assert!(!forked.contains(team, &roster.pin(team)));
        // Another list does not accept the chain.
        assert!(roster.verify(Uuid::new_v4()).is_err());
        // Neither does a changed name pass.
        let mut renamed = roster.clone();
        renamed.0[1].name = "Boss".into();
        assert!(renamed.verify(team).is_err());
    }
}
